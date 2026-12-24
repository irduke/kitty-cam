//! Any camera that has a command which writes H.264 video to its standard output.

use std::{
    convert::Infallible,
    future::pending,
    io::{Error, ErrorKind, Result},
    process::Stdio,
    time::Duration,
};

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    sync::{broadcast, watch},
    time::{Instant, sleep, timeout},
};

use crate::{
    camera::{Frame, LiveCamera, Wanted},
    h264::{Picture, Pictures},
    quality::Quality,
};

const READ_SIZE: usize = 16 * 1024;
/// Far more than any real picture, so whatever is arriving is not video.
const LARGEST_PICTURE: usize = 4 * 1024 * 1024;
const LONGEST_SILENCE: Duration = Duration::from_secs(10);
const FIRST_PAUSE: Duration = Duration::from_millis(500);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// How long to film after the last viewer has left, who may be about to return.
const LINGER: Duration = Duration::from_secs(30);
/// Video clocks tick 90,000 times a second, and pictures on the same tick would become one.
const SMALLEST_GAP: Duration = Duration::from_millis(1);
/// How long killed processes may take to disappear. It is almost always a few milliseconds.
const LONGEST_FAREWELL: Duration = Duration::from_secs(1);

/// Runs `command`, a program and its arguments, while somebody watches, and runs it again
/// whenever it stops.
/// Its video needs regular IDR keyframes, where new viewers start, and no B-frames.
/// `{width}`, `{height}` and `{bitrate}` in it are filled in to match the chosen quality, and
/// it runs again when that changes them. Must be called within a Tokio runtime.
pub fn start(command: Vec<String>) -> LiveCamera {
    LiveCamera::start(|frames, wanted| keep_running(command, wanted, frames))
}

async fn keep_running(
    template: Vec<String>,
    wanted: watch::Receiver<Wanted>,
    frames: broadcast::Sender<Frame>,
) {
    let mut clock = Clock::start();
    let mut patience = Patience::default();

    loop {
        let words = filled_in(&template, wanted.borrow().quality);
        let started = Instant::now();
        let change = change_from(&words, &template, &wanted);
        if let Some(problem) = run(&words, &frames, &mut clock, change).await {
            let pause = patience.pause_after(started.elapsed());
            let program = words.first().map_or("", String::as_str);
            eprintln!("camera command {program:?}: {problem}, trying again in {pause:?}");
            let cut_short = async {
                tokio::select! {
                    () = change_from(&words, &template, &wanted) => {}
                    () = somebody_starts_watching(&wanted) => {}
                }
            };
            // Either way it is time to look again at what is wanted.
            let _ = timeout(pause, cut_short).await;
        } else {
            patience.ran_for(started.elapsed());
        }
        // Not before the first run, so that the log shows at once whether the camera works.
        until(&wanted, |wanted| wanted.watched).await;
    }
}

fn filled_in(template: &[String], quality: Quality) -> Vec<String> {
    let (width, height) = quality.size();
    let fill_in = |word: &String| {
        word.replace("{width}", &width.to_string())
            .replace("{height}", &height.to_string())
            .replace("{bitrate}", &quality.bitrate().to_string())
    };
    template.iter().map(fill_in).collect()
}

/// Waits until `words` is no longer the command to run.
async fn change_from(words: &[String], template: &[String], wanted: &watch::Receiver<Wanted>) {
    let needs_another = |wanted: &Wanted| filled_in(template, wanted.quality) != words;
    tokio::select! {
        () = until(wanted, needs_another) => {}
        () = nobody_watches(wanted) => {}
    }
}

/// Waits until nobody has watched for a while.
async fn nobody_watches(wanted: &watch::Receiver<Wanted>) {
    loop {
        until(wanted, |wanted| !wanted.watched).await;
        let somebody = until(wanted, |wanted| wanted.watched);
        if timeout(LINGER, somebody).await.is_err() {
            return;
        }
    }
}

/// Waits for a viewer to come when there was none.
async fn somebody_starts_watching(wanted: &watch::Receiver<Wanted>) {
    until(wanted, |wanted| !wanted.watched).await;
    until(wanted, |wanted| wanted.watched).await;
}

async fn until(wanted: &watch::Receiver<Wanted>, is_so: impl FnMut(&Wanted) -> bool) {
    if wanted.clone().wait_for(is_so).await.is_err() {
        // The camera was dropped, which ends this task.
        pending().await
    }
}

/// Runs the command until there is a problem, which it returns, or until `change`. By then the
/// command and everything it started have ended.
async fn run(
    words: &[String],
    frames: &broadcast::Sender<Frame>,
    clock: &mut Clock,
    change: impl Future<Output = ()>,
) -> Option<Error> {
    let mut group = match Group::start(words) {
        Ok(group) => group,
        Err(problem) => return Some(problem),
    };
    let output = group.leader.stdout.take().expect("the output is piped");
    let problem = tokio::select! {
        Err(problem) = film(output, frames, clock) => Some(problem),
        () = change => None,
    };
    group.end().await;
    problem
}

/// A command and every process it started, which are killed when this is dropped.
struct Group {
    leader: Child,
    id: Option<Pid>,
}

impl Group {
    fn start(words: &[String]) -> Result<Self> {
        let mut words = words.iter();
        let program = words.next().map_or("", String::as_str);
        let leader = Command::new(program)
            .args(words)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true)
            .spawn()?;
        let id = leader.id().and_then(|id| i32::try_from(id).ok());
        Ok(Self {
            leader,
            id: id.and_then(Pid::from_raw),
        })
    }

    /// Kills them all and waits until they have gone, so that the camera is free again.
    async fn end(mut self) {
        self.kill();
        let Some(id) = self.id.take() else { return };
        let gone = async {
            // Fails only when it was waited for before.
            let _ = self.leader.wait().await;
            while test_kill_process_group(id).is_ok() {
                sleep(Duration::from_millis(5)).await;
            }
        };
        if timeout(LONGEST_FAREWELL, gone).await.is_err() {
            eprintln!("the camera command has not ended yet");
        }
    }

    fn kill(&self) {
        if let Some(id) = self.id {
            // Fails only when they have all ended already.
            let _ = kill_process_group(id, Signal::KILL);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Sends every picture in `output` as it arrives, until there is a problem.
async fn film(
    mut output: impl AsyncRead + Unpin,
    frames: &broadcast::Sender<Frame>,
    clock: &mut Clock,
) -> Result<Infallible> {
    let mut pictures = Pictures::default();
    loop {
        let picture = timeout(LONGEST_SILENCE, next_picture(&mut output, &mut pictures))
            .await
            .map_err(|_| Error::new(ErrorKind::TimedOut, "no pictures for too long"))??;
        // Sending only fails when nobody is watching, which is fine.
        let _ = frames.send(Frame {
            data: picture.data,
            timestamp: clock.next_timestamp(),
            is_keyframe: picture.is_keyframe,
        });
    }
}

async fn next_picture(
    output: &mut (impl AsyncRead + Unpin),
    pictures: &mut Pictures,
) -> Result<Picture> {
    let mut buffer = [0; READ_SIZE];
    loop {
        if let Some(picture) = pictures.next() {
            return Ok(picture);
        }
        if pictures.unfinished() > LARGEST_PICTURE {
            let problem = "the output is not H.264 video";
            return Err(Error::new(ErrorKind::InvalidData, problem));
        }
        match output.read(&mut buffer).await? {
            0 => return Err(Error::new(ErrorKind::UnexpectedEof, "the video ended")),
            length => pictures.push(&buffer[..length]),
        }
    }
}

/// Gives each picture the time it arrived, counted from when the camera started.
struct Clock {
    started: Instant,
    earliest_next: Duration,
}

impl Clock {
    fn start() -> Self {
        Self {
            started: Instant::now(),
            earliest_next: Duration::ZERO,
        }
    }

    fn next_timestamp(&mut self) -> Duration {
        let timestamp = self.started.elapsed().max(self.earliest_next);
        self.earliest_next = timestamp + SMALLEST_GAP;
        timestamp
    }
}

/// Decides how long to wait before running the command again.
struct Patience {
    next_pause: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            next_pause: FIRST_PAUSE,
        }
    }
}

impl Patience {
    /// A long run shows that the command works, so the next pause is short again.
    fn ran_for(&mut self, run: Duration) {
        if run > LONGEST_PAUSE {
            self.next_pause = FIRST_PAUSE;
        }
    }

    /// The pause after a run of this length. It grows while the command keeps failing.
    fn pause_after(&mut self, run: Duration) -> Duration {
        self.ran_for(run);
        let pause = self.next_pause;
        self.next_pause = (pause * 2).min(LONGEST_PAUSE);
        pause
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{duplex, repeat};

    use super::*;

    async fn film_until_problem(output: impl AsyncRead + Unpin) -> (Vec<Frame>, ErrorKind) {
        let frames = broadcast::Sender::new(100);
        let mut filmed = frames.subscribe();
        let Err(problem) = film(output, &frames, &mut Clock::start()).await;
        let filmed = std::iter::from_fn(|| filmed.try_recv().ok()).collect();
        (filmed, problem.kind())
    }

    #[tokio::test]
    async fn pictures_that_arrive_together_get_separate_timestamps() {
        let clip: &[u8] = include_bytes!("../assets/test-pattern.h264");

        let (frames, problem) = film_until_problem(clip).await;

        assert_eq!(problem, ErrorKind::UnexpectedEof);
        assert_eq!(frames.len(), 59, "the last picture may have been cut short");
        for pair in frames.windows(2) {
            assert!(pair[1].timestamp - pair[0].timestamp >= SMALLEST_GAP);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_a_silent_command() {
        let (_command, output) = duplex(1);
        let started = Instant::now();

        let (_, problem) = film_until_problem(output).await;

        assert_eq!(problem, ErrorKind::TimedOut);
        assert_eq!(started.elapsed(), LONGEST_SILENCE);
    }

    #[tokio::test]
    async fn gives_up_on_endless_output_without_pictures() {
        let (_, problem) = film_until_problem(repeat(b'?')).await;
        assert_eq!(problem, ErrorKind::InvalidData);
    }

    #[test]
    fn waits_longer_for_a_camera_that_keeps_failing() {
        let mut patience = Patience::default();
        let instantly = Duration::ZERO;
        let pauses = [(); 7].map(|()| patience.pause_after(instantly).as_millis());
        assert_eq!(pauses, [500, 1000, 2000, 4000, 8000, 10_000, 10_000]);
        let pause = patience.pause_after(Duration::from_secs(60));
        assert_eq!(pause.as_millis(), 500, "it worked for a while");
    }

    #[tokio::test]
    async fn a_command_without_video_is_ended_before_the_next_run() {
        let dir = tempfile::TempDir::new().unwrap();
        let pid_file = dir.path().join("pids");
        let script = format!("echo $$ >> {}; exec sleep 60 >&-", pid_file.display());
        let _camera = start(vec!["sh".into(), "-c".into(), script]);

        let first = timeout(Duration::from_secs(5), async {
            loop {
                let pids = std::fs::read_to_string(&pid_file).unwrap_or_default();
                if let [first, _second, ..] = pids.lines().collect::<Vec<_>>()[..] {
                    return first.to_owned();
                }
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the command runs again");

        assert!(!std::path::Path::new("/proc").join(first).exists());
    }
}
