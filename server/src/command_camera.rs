//! Runs a command that films in both qualities, and runs it again whenever it stops.

use std::{
    convert::Infallible,
    future::pending,
    io::{Error, ErrorKind, Result},
    process::Stdio,
    sync::Mutex,
    time::Duration,
};

use bytes::Bytes;
use command_fds::{CommandFdExt, FdMapping};
use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    net::unix::pipe,
    process::{Child, Command},
    sync::{broadcast, watch},
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{
    camera::{Feeds, Frame, LONGEST_SILENCE, LiveCamera, Still, Stills},
    h264::{Picture, Pictures},
    jpeg::Jpegs,
    switch::Switch,
    wanted::until_told,
};

/// Where a command writes its still pictures.
const STILLS_DESCRIPTOR: i32 = 3;
const READ_SIZE: usize = 16 * 1024;
/// While no video is wanted, one still in this time is enough, which saves whoever receives them
/// processor time. Of five pictures a second it takes about two.
const RESTING_GAP: Duration = Duration::from_millis(400);
/// Far more than any real picture, so whatever is arriving is not video.
const LARGEST_PICTURE: usize = 4 * 1024 * 1024;
const FIRST_PAUSE: Duration = Duration::from_millis(500);
const LONGEST_PAUSE: Duration = Duration::from_secs(10);
/// The longest pause while nobody watches a camera that gives stills all day. It keeps a broken one
/// from filling the log.
const LONGEST_RESTING_PAUSE: Duration = Duration::from_secs(5 * 60);
/// How long to film after the last viewer has left, who may be about to return.
const LINGER: Duration = Duration::from_secs(30);
/// Video clocks tick 90,000 times a second, and pictures on the same tick would become one.
const SMALLEST_GAP: Duration = Duration::from_millis(1);
/// How long what waited to be written may take to come, once there is room for it. Longer would more
/// often throw away the first new keyframe too, and the next one comes a second later.
const OLD_VIDEO: Duration = Duration::from_millis(50);
/// How long killed processes may take to disappear. It is almost always a few milliseconds.
const LONGEST_FAREWELL: Duration = Duration::from_secs(1);

/// Runs `command`, a program and its arguments, while a feed is wanted and `switch` is on. It
/// writes the high quality to its standard output, and the low one to its standard input, which is
/// otherwise unused and can be any pipe. Both need regular IDR keyframes, where new viewers start,
/// and no B-frames. Must be called within a Tokio runtime.
///
/// Unless `stills` is `Never`, it also writes JPEG files to file descriptor 3, one after the other,
/// and the newest one is passed on in what is returned. The video goes on whether or not anybody
/// receives them, and whether or not there are any.
///
/// With `AllDay`, the command goes on while neither feed is wanted, and pictures are passed on less
/// often then. Its video is not read meanwhile, and pictures that end or stay away are a problem.
/// Once nobody receives them any more, it rests again.
pub fn start(
    command: Vec<String>,
    stills: Stills,
    switch: Switch,
) -> (LiveCamera, watch::Receiver<Still>) {
    let (newest, received) = watch::channel(Still::default());
    let all_day = stills == Stills::AllDay;
    let newest = (stills != Stills::Never).then_some(newest);
    let camera = LiveCamera::start(switch.clone(), move |frames, watched| {
        keep_running(command, newest, all_day, switch, frames, watched)
    });
    (camera, received)
}

async fn keep_running(
    words: Vec<String>,
    stills: Option<watch::Sender<Still>>,
    all_day: bool,
    switch: Switch,
    frames: Feeds<broadcast::Sender<Frame>>,
    watched: Feeds<watch::Receiver<bool>>,
) {
    let clock = Mutex::new(Clock::start());
    // Whether to film although nobody has asked yet, which only a start of the service does.
    let mut at_first = switch.is_on();
    // Whether the camera is to go on while neither feed is wanted.
    let stays_on = || all_day && stills.as_ref().is_some_and(|stills| !stills.is_closed());

    loop {
        // Turning off waits until the command has been killed.
        let _in_use = switch.on().await;
        // Each time that it is on, earlier failures are forgotten.
        let mut patience = Patience::default();
        loop {
            let until_wanted = async {
                // Not before the first run, so that the log shows at once whether the camera works.
                if !at_first && !stays_on() {
                    tokio::select! {
                        () = until_told(&watched.high, true) => {}
                        () = until_told(&watched.low, true) => {}
                    }
                }
            };
            tokio::select! {
                // First, so that a camera that is off is not run.
                biased;
                () = switch.off() => break,
                () = until_wanted => {}
            }
            let started = Instant::now();
            let pictures = stills.as_ref().map(|stills| (stills, stays_on()));
            let trouble = run(
                &words, pictures, at_first, &switch, &frames, &watched, &clock,
            )
            .await;
            at_first = false;
            let Some((problem, worked_until)) = trouble else {
                patience.ran_for(started.elapsed(), LONGEST_PAUSE);
                continue;
            };
            let pausing = async {
                let nobody_watches = !*watched.high.borrow() && !*watched.low.borrow();
                let resting = stays_on() && nobody_watches;
                let longest = if resting {
                    LONGEST_RESTING_PAUSE
                } else {
                    LONGEST_PAUSE
                };
                let pause = patience.pause_after(worked_until - started, longest);
                let program = words.first().map_or("", String::as_str);
                eprintln!("camera command {program:?}: {problem}, trying again in {pause:?}");
                let newcomer = async {
                    if resting {
                        tokio::select! {
                            () = until_told(&watched.high, true) => {}
                            () = until_told(&watched.low, true) => {}
                        }
                    } else {
                        tokio::select! {
                            () = somebody_starts_watching(&watched.high) => {}
                            () = somebody_starts_watching(&watched.low) => {}
                        }
                    }
                };
                // Either way it is time to look again at what is wanted.
                let _ = timeout(pause, newcomer).await;
            };
            tokio::select! {
                biased;
                () = switch.off() => break,
                () = pausing => {}
            }
        }
        at_first = false;
    }
}

/// Runs the command until there is a problem, which it returns with the time until which the
/// command worked. Otherwise it returns once neither quality is wanted any more, unless the camera
/// is to stay on then, or at once when `switch` is turned off. By then the command and everything
/// it started have been killed, and have ended unless they take too long over it.
async fn run(
    words: &[String],
    stills: Option<(&watch::Sender<Still>, bool)>,
    at_first: bool,
    switch: &Switch,
    frames: &Feeds<broadcast::Sender<Frame>>,
    watched: &Feeds<watch::Receiver<bool>>,
    clock: &Mutex<Clock>,
) -> Option<(Error, Instant)> {
    let (mut group, low, pipe) = match Group::start(words, stills.is_some()) {
        Ok(started) => started,
        Err(problem) => return Some((problem, Instant::now())),
    };
    let high = group.leader.stdout.take().expect("the output is piped");
    let stays_on = stills.is_some_and(|(_, stays_on)| stays_on);
    // With nobody watching, as at first, it films the high quality.
    let low_watched = *watched.low.borrow();
    let high_wanted = *watched.high.borrow() || (!low_watched && (at_first || !stays_on));
    let wanted = Feeds {
        high: watch::Sender::new(high_wanted),
        low: watch::Sender::new(low_watched),
    };
    // Whether neither quality is wanted.
    let resting = watch::Sender::new(!high_wanted && !low_watched);
    let lingering = async {
        tokio::join!(
            linger(&watched.high, &wanted.high),
            linger(&watched.low, &wanted.low)
        )
    };
    let passed_on = async {
        let Some(((stills, _), pipe)) = stills.zip(pipe) else {
            return pending().await;
        };
        let trouble = pass_on(pipe, stills, resting.subscribe()).await;
        if !stays_on {
            // It rests now, as `done` sees too, and its pictures are no concern.
            pending::<()>().await;
        }
        trouble
    };
    let done = async {
        // A camera that stays on for its stills rests once nobody receives them any more.
        if let Some((stills, true)) = stills {
            stills.closed().await;
        }
        until_told(&resting.subscribe(), true).await;
    };
    let now = |problem| Some((problem, Instant::now()));
    let trouble = tokio::select! {
        problem = film_while_wanted(high, &frames.high, clock, wanted.high.subscribe()) => now(problem),
        problem = film_while_wanted(low, &frames.low, clock, wanted.low.subscribe()) => now(problem),
        trouble = passed_on => Some(trouble),
        () = done => None,
        () = switch.off() => None,
        never = note_resting(wanted.high.subscribe(), wanted.low.subscribe(), &resting) => match never {},
        (never, _) = lingering => match never {},
    };
    group.end().await;
    trouble
}

/// Passes on the pictures in `pipe`, and less often while `resting`, which is while no video is
/// wanted. Goes on until dropped, or until the pictures have ended or stayed away for too long while
/// resting, and then the run is over for whoever receives them. Returns what was wrong, and when the
/// last picture came.
async fn pass_on(
    mut pipe: impl AsyncRead + Unpin,
    stills: &watch::Sender<Still>,
    resting: watch::Receiver<bool>,
) -> (Error, Instant) {
    let _until_dropped = EndOfRun(stills);
    let came = watch::Sender::new(Instant::now());
    let problem = tokio::select! {
        problem = async {
            let mut jpegs = Jpegs::default();
            let mut next = Instant::now();
            // All are read, also when not all are passed on, so that the one passed on is new.
            let problem = loop {
                let jpeg = match next_still(&mut pipe, &mut jpegs).await {
                    Ok(jpeg) => jpeg,
                    Err(problem) => break problem,
                };
                let now = Instant::now();
                came.send_replace(now);
                if !*resting.borrow() || now >= next {
                    next = now + RESTING_GAP;
                    stills.send_modify(|still| still.jpeg = Some(jpeg));
                }
            };
            drop(pipe);
            // While there is video, it shows that the camera works.
            until_told(&resting, true).await;
            problem
        } => problem,
        () = silence(came.subscribe(), resting.clone()) => {
            Error::new(ErrorKind::TimedOut, "no still pictures for too long")
        }
    };
    let last = *came.borrow();
    (problem, last)
}

async fn next_still(pipe: &mut (impl AsyncRead + Unpin), jpegs: &mut Jpegs) -> Result<Bytes> {
    let mut buffer = [0; READ_SIZE];
    loop {
        if let Some(jpeg) = jpegs.next()? {
            return Ok(jpeg);
        }
        match pipe.read(&mut buffer).await? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            length => jpegs.push(&buffer[..length]),
        }
    }
}

/// Waits until there has been no picture for too long while `resting`, counted from when that
/// began at the earliest.
async fn silence(came: watch::Receiver<Instant>, resting: watch::Receiver<bool>) {
    loop {
        until_told(&resting, true).await;
        let since = Instant::now();
        while *resting.borrow() {
            let due = since.max(*came.borrow()) + LONGEST_SILENCE;
            if due <= Instant::now() {
                return;
            }
            sleep_until(due).await;
        }
    }
}

/// Says that the run of the camera is over when this is dropped.
struct EndOfRun<'a>(&'a watch::Sender<Still>);

impl Drop for EndOfRun<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|still| {
            still.runs_over += 1;
            still.jpeg = None;
        });
    }
}

/// Keeps a quality wanted while somebody watches it, and for a while after.
async fn linger(watched: &watch::Receiver<bool>, wanted: &watch::Sender<bool>) -> Infallible {
    loop {
        if !*wanted.borrow() {
            until_told(watched, true).await;
            wanted.send_replace(true);
        }
        until_told(watched, false).await;
        if timeout(LINGER, until_told(watched, true)).await.is_err() {
            wanted.send_replace(false);
        }
    }
}

/// Keeps `resting` true while neither quality is wanted.
async fn note_resting(
    mut high: watch::Receiver<bool>,
    mut low: watch::Receiver<bool>,
    resting: &watch::Sender<bool>,
) -> Infallible {
    loop {
        let neither = !*high.borrow_and_update() && !*low.borrow_and_update();
        resting.send_replace(neither);
        // Their senders last as long as the run does.
        tokio::select! {
            _ = high.changed() => {}
            _ = low.changed() => {}
        }
    }
}

/// Films one quality while it is wanted, until there is a problem. Nobody reads it otherwise, so
/// its pipe fills up, and its encoder waits at no cost.
async fn film_while_wanted(
    mut output: impl AsyncRead + Unpin,
    frames: &broadcast::Sender<Frame>,
    clock: &Mutex<Clock>,
    wanted: watch::Receiver<bool>,
) -> Error {
    loop {
        if !*wanted.borrow() {
            until_told(&wanted, true).await;
            throw_away_old_video(&mut output).await;
        }
        tokio::select! {
            Err(problem) = film(&mut output, frames, clock) => return problem,
            () = until_told(&wanted, false) => {}
        }
    }
}

/// Empties the pipe of old video, and what the command could not write while it was full, which it
/// writes as soon as there is room. What comes next may begin in the middle of a picture.
async fn throw_away_old_video(output: &mut (impl AsyncRead + Unpin)) {
    let mut buffer = [0; READ_SIZE];
    let emptying = async { while matches!(output.read(&mut buffer).await, Ok(1..)) {} };
    // The end of the pipe, or a problem with it, is for whoever reads next.
    let _ = timeout(OLD_VIDEO, emptying).await;
}

/// Waits for a viewer to come when there was none.
async fn somebody_starts_watching(watched: &watch::Receiver<bool>) {
    until_told(watched, false).await;
    until_told(watched, true).await;
}

/// A command and every process it started, which are killed when this is dropped.
struct Group {
    leader: Child,
    id: Option<Pid>,
}

impl Group {
    /// Also returns the reading end of the pipe that is the command's standard input and, if
    /// `with_stills`, of one for still pictures.
    fn start(
        words: &[String],
        with_stills: bool,
    ) -> Result<(Self, pipe::Receiver, Option<pipe::Receiver>)> {
        let (input, low) = pipe::pipe()?;
        let mut words = words.iter();
        let program = words.next().map_or("", String::as_str);
        let mut command = Command::new(program);
        command
            .args(words)
            .stdin(Stdio::from(input.into_blocking_fd()?))
            .stdout(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        let stills = with_stills
            .then(|| pipe_to(&mut command, STILLS_DESCRIPTOR))
            .transpose()?;
        let leader = command.spawn()?;
        // It holds the writing ends, and the pipes would never end.
        drop(command);
        let id = leader.id().and_then(|id| i32::try_from(id).ok());
        let id = id.and_then(Pid::from_raw);
        Ok((Self { leader, id }, low, stills))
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

/// Gives the command a pipe to write to at `descriptor`, and returns the end to read it from.
fn pipe_to(command: &mut Command, descriptor: i32) -> Result<pipe::Receiver> {
    let (writer, reader) = pipe::pipe()?;
    let mapping = FdMapping {
        parent_fd: writer.into_blocking_fd()?,
        child_fd: descriptor,
    };
    command
        .fd_mappings(vec![mapping])
        .expect("one mapping cannot collide with itself");
    Ok(reader)
}

/// Sends every picture in `output` as it arrives, from the first keyframe on, until there is a
/// problem.
async fn film(
    mut output: impl AsyncRead + Unpin,
    frames: &broadcast::Sender<Frame>,
    clock: &Mutex<Clock>,
) -> Result<Infallible> {
    let mut pictures = Pictures::default();
    loop {
        let picture = timeout(LONGEST_SILENCE, next_picture(&mut output, &mut pictures))
            .await
            .map_err(|_| Error::new(ErrorKind::TimedOut, "no pictures for too long"))??;
        // Sending only fails when nobody is watching, which is fine.
        let _ = frames.send(Frame {
            data: picture.data,
            timestamp: clock.lock().expect("no holder panics").next_timestamp(),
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
    fn ran_for(&mut self, run: Duration, longest: Duration) {
        if run > longest {
            self.next_pause = FIRST_PAUSE;
        }
    }

    /// The pause after a run that worked this long, `longest` at most. It grows while the command
    /// keeps failing.
    fn pause_after(&mut self, run: Duration, longest: Duration) -> Duration {
        self.ran_for(run, longest);
        let pause = self.next_pause.min(longest);
        self.next_pause = (self.next_pause * 2).min(LONGEST_RESTING_PAUSE);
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
        let Err(problem) = film(output, &frames, &Mutex::new(Clock::start())).await;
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
        let after = |patience: &mut Patience, run| patience.pause_after(run, LONGEST_PAUSE);
        let pauses = [(); 7].map(|()| after(&mut patience, instantly).as_millis());
        assert_eq!(pauses, [500, 1000, 2000, 4000, 8000, 10_000, 10_000]);
        let pause = after(&mut patience, Duration::from_secs(60));
        assert_eq!(pause.as_millis(), 500, "it worked for a while");
        for expected in [1000, 2000, 4000] {
            let pause = patience.pause_after(Duration::from_secs(60), LONGEST_RESTING_PAUSE);
            assert_eq!(
                pause.as_millis(),
                expected,
                "too short while nobody watches"
            );
        }
    }

    #[tokio::test]
    async fn a_command_without_video_is_ended_before_the_next_run() {
        let dir = tempfile::TempDir::new().unwrap();
        let pid_file = dir.path().join("pids");
        let script = format!("echo $$ >> {}; exec sleep 60 >&-", pid_file.display());
        let command = vec!["sh".into(), "-c".into(), script];
        let _camera = start(command, Stills::Never, Switch::default());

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
