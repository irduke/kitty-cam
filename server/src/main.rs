//! The service that runs on the server, and the commands to manage it.

use std::{
    error::Error,
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use clap::{Parser, Subcommand, ValueEnum};
use kittycam::{
    Asset,
    access::{Access, Moment},
    admin::{self, Command},
    camera::Camera,
    cats::{
        Cat, Detector,
        clips::{self, Recorder},
        history::History,
        kept::{self, Keeper},
        model::Model,
        trial, visits,
    },
    film_command,
    gstreamer_camera::{self, Rotation, Source},
    notifications::Notifier,
    notify_command,
    remote::{self, Remote},
    router,
    switch::Switch,
    test_pattern,
    viewers::Viewers,
};
use rust_embed::RustEmbed;
use tokio::{
    net::TcpListener,
    signal::{
        ctrl_c,
        unix::{SignalKind, signal},
    },
    sync::watch,
};
use url::Url;

#[derive(Parser)]
struct Args {
    /// Where the service keeps the paired phones.
    #[arg(long, env = "KITTYCAM_DATA_DIR", default_value = kittycam::USUAL_DATA_DIR)]
    data_dir: PathBuf,
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run the service.
    Serve {
        /// Address to listen on, with TCP for the app and UDP for video.
        #[arg(long, env = "KITTYCAM_ADDR", default_value = "127.0.0.1:8080")]
        addr: SocketAddr,
        /// Address that phones open the app at. Passkeys only work there.
        #[arg(long, env = "KITTYCAM_ORIGIN", default_value = "http://localhost:8080")]
        origin: Url,
        #[command(flatten)]
        camera: CameraOptions,
        #[command(flatten)]
        pictures: PictureOptions,
        /// Keep a clip of the start of each visit, in `clips` in the data directory, for the app to
        /// play. People may be in them. Needs cat detection all day.
        #[arg(
            long,
            env = "KITTYCAM_KEEP_CLIPS",
            value_parser = clap::builder::BoolishValueParser::new()
        )]
        keep_clips: bool,
        #[command(flatten)]
        remote: remote::Options,
    },
    /// Show a QR code that pairs a new phone.
    Pair,
    /// List the paired phones.
    Phones,
    /// Lock out a lost phone at once.
    Revoke { name: String },
    /// Send a notification about the cats' visits that none has told of yet.
    WrapUp {
        /// Without a sound.
        #[arg(long)]
        silent: bool,
    },
    /// Send a notification to every phone that has them on.
    Notify {
        /// At most 60 characters.
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        /// At most 200 characters.
        #[arg(long, default_value = "", allow_hyphen_values = true)]
        body: String,
        /// Without a sound.
        #[arg(long)]
        silent: bool,
    },
    /// Start the camera for a while, without watching it.
    Film {
        /// 1 to 10.
        #[arg(
            long,
            value_parser = clap::value_parser!(u8).range(1..=i64::from(film_command::MOST_MINUTES))
        )]
        minutes: u8,
    },
    /// Look for cats in pictures that were kept, as the service would, and tell of the visits that it
    /// would have reported and how long a look takes. Needs no running service.
    Try {
        /// The model to try, an ONNX file, in place of the one that comes with kitty-cam.
        #[arg(long)]
        model: Option<PathBuf>,
        /// The folder with the pictures, named as kitty-cam names them.
        pictures: PathBuf,
    },
}

#[derive(clap::Args)]
struct CameraOptions {
    /// A real camera, as the start of a GStreamer pipeline that gives raw video, such as
    /// `v4l2src device=/dev/video0 ! image/jpeg,width=1280,height=720 ! jpegdec`. It is split at
    /// spaces, without a shell, and needs GStreamer. Without one, there is a test pattern.
    #[arg(long, env = "KITTYCAM_CAMERA")]
    camera: Option<Source>,
    /// Degrees to turn the camera's picture.
    #[arg(long, env = "KITTYCAM_CAMERA_ROTATION", default_value = "0")]
    camera_rotation: Rotation,
    /// Pictures each second from the camera.
    #[arg(
        long,
        env = "KITTYCAM_CAMERA_FRAME_RATE",
        default_value_t = 30,
        value_parser = clap::value_parser!(u32).range(1..=30)
    )]
    camera_frame_rate: u32,
    /// When to look for cats. The test pattern always has one.
    #[arg(long, env = "KITTYCAM_CAT_DETECTION", value_enum, default_value_t = CatDetection::Off)]
    cat_detection: CatDetection,
    /// A model to look for cats with, an ONNX file, in place of the one that comes with kitty-cam.
    /// If it cannot be used, the log says why, and that one is used after all.
    #[arg(long, env = "KITTYCAM_MODEL")]
    model: Option<PathBuf>,
}

#[derive(clap::Args)]
struct PictureOptions {
    /// Keep some of the pictures that cats are looked for in, in `pictures` in the data directory,
    /// to test and improve the detector with. People may be in them.
    #[arg(
        long,
        env = "KITTYCAM_KEEP_PICTURES",
        value_parser = clap::builder::BoolishValueParser::new()
    )]
    keep_pictures: bool,
    /// Days after which a kept picture is deleted, at most 3650.
    #[arg(
        long,
        env = "KITTYCAM_PICTURE_DAYS",
        default_value_t = 3,
        value_parser = clap::value_parser!(u32).range(1..=3650)
    )]
    picture_days: u32,
    /// Space that kept pictures may take together, in millions of bytes, at least 100.
    #[arg(
        long,
        env = "KITTYCAM_PICTURE_MEGABYTES",
        default_value_t = 2000,
        value_parser = clap::value_parser!(u64).range(100..)
    )]
    picture_megabytes: u64,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum CatDetection {
    /// Never.
    Off,
    /// While somebody watches, and show phones where cats are.
    WhileWatched,
    /// Also while nobody watches, without making video, and send a notification when one comes.
    AllDay,
}

impl CameraOptions {
    /// Returns the camera and where it sees cats, which stays silent unless asked to look. Pictures
    /// that are looked at are kept in `keep_in`, if given. Neither does anything while `switch` is
    /// off.
    fn open(
        self,
        keep_in: Option<&Path>,
        switch: Switch,
    ) -> (Arc<dyn Camera>, watch::Receiver<Vec<Cat>>) {
        let keeps_none = || {
            if keep_in.is_some() {
                eprintln!("no pictures are kept, as that needs a real camera and cat detection");
            }
        };
        match self.camera {
            Some(source) => {
                let (rotation, frame_rate) = (self.camera_rotation, self.camera_frame_rate);
                // Without the detector there is still the video, which matters more.
                let looks = self.cat_detection != CatDetection::Off;
                let detector = looks.then(|| load_model(self.model.as_deref())).flatten();
                if let Some(detector) = detector {
                    let (found, cats) = watch::channel(vec![]);
                    let keeper = keep_in.map(|data_dir| {
                        let directory = data_dir.join(kept::DIRECTORY);
                        let directory = directory.display();
                        eprintln!("keeping pictures of what it looks at in {directory}");
                        Keeper::start(data_dir, detector.picture_size(), Arc::new(Moment::now))
                    });
                    let camera = gstreamer_camera::start_with_cats(
                        source,
                        rotation,
                        frame_rate,
                        detector,
                        found,
                        self.cat_detection == CatDetection::AllDay,
                        keeper,
                        switch,
                    );
                    (Arc::new(camera), cats)
                } else {
                    keeps_none();
                    let camera = gstreamer_camera::start(source, rotation, frame_rate, switch);
                    (Arc::new(camera), no_cats())
                }
            }
            None => {
                keeps_none();
                let cats = if self.cat_detection == CatDetection::Off {
                    no_cats()
                } else {
                    test_pattern::cats(switch.clone())
                };
                (Arc::new(test_pattern::start(switch)), cats)
            }
        }
    }
}

/// The model in `file`, or the one that is built in if there is no file or it cannot be used.
fn load_model(file: Option<&Path>) -> Option<Model> {
    if let Some(file) = file {
        let name = file.display();
        match Model::from_file(file) {
            Ok(model) => {
                eprintln!("looking for cats with the model in {name}");
                return Some(model);
            }
            Err(problem) => eprintln!(
                "cannot use the model in {name}, so the one that comes with kitty-cam looks for \
                 cats: {problem}"
            ),
        }
    }
    Model::built_in()
        .inspect_err(|problem| eprintln!("cannot look for cats: {problem}"))
        .ok()
}

fn try_model(model: Option<&Path>, pictures: &Path) -> Result<(), Box<dyn Error>> {
    let model = model.map_or_else(Model::built_in, Model::from_file)?;
    trial::run(model, pictures, &mut io::stdout())
}

/// For a camera that nobody looks for cats in.
fn no_cats() -> watch::Receiver<Vec<Cat>> {
    watch::channel(vec![]).1
}

/// The compiled web app, built into the program by `make build`.
#[derive(RustEmbed)]
#[folder = "../web/dist"]
#[allow_missing = true]
struct WebApp;

fn find_asset(path: &str) -> Option<Asset> {
    WebApp::get(path).map(|file| Asset {
        content_type: file.metadata.mimetype().to_owned(),
        bytes: file.data.into_owned(),
    })
}

fn main() -> ExitCode {
    let Args { data_dir, task } = Args::parse();
    let result = match task {
        Task::Serve {
            addr,
            origin,
            camera,
            pictures,
            keep_clips,
            remote,
        } => serve(
            &data_dir, addr, &origin, camera, &pictures, keep_clips, remote,
        ),
        Task::Pair => tell(admin::send(&data_dir, &Command::Pair)),
        Task::Phones => tell(admin::send(&data_dir, &Command::Phones)),
        Task::Revoke { name } => tell(admin::send(&data_dir, &Command::Revoke { name })),
        Task::WrapUp { silent } => tell(admin::send(&data_dir, &Command::WrapUp { silent })),
        Task::Notify {
            title,
            body,
            silent,
        } => {
            let request = notify_command::Request {
                title,
                body,
                silent,
            };
            tell(notify_command::send(&data_dir, &request))
        }
        Task::Film { minutes } => {
            let request = film_command::Request { minutes };
            tell(film_command::send(&data_dir, &request))
        }
        Task::Try { model, pictures } => try_model(model.as_deref(), &pictures)
            .map_err(|problem| io::Error::other(problem.to_string())),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn tell(reply: io::Result<String>) -> io::Result<()> {
    let reply = reply?;
    if !reply.is_empty() {
        writeln!(io::stdout(), "{reply}")?;
    }
    Ok(())
}

/// Runs until the service is told to stop. Returning drops the camera, which ends its command.
#[tokio::main]
async fn serve(
    data_dir: &Path,
    addr: SocketAddr,
    origin: &Url,
    camera: CameraOptions,
    pictures: &PictureOptions,
    keep_clips: bool,
    options: remote::Options,
) -> io::Result<()> {
    let mut terminated = signal(SignalKind::terminate())?;
    let remote =
        Remote::for_origin(origin, addr.port(), data_dir, options).map_err(io::Error::other)?;
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let access = Access::open(data_dir, origin, Arc::new(Moment::now))?;
    let notifier = Notifier::open(data_dir, access.clone());
    let all_day = camera.cat_detection == CatDetection::AllDay;
    let limits = kept::Limits {
        days: pictures.picture_days,
        megabytes: pictures.picture_megabytes,
    };
    // Also while none are kept, for those that are left from before.
    let tidying = kept::tidy_regularly(data_dir.to_owned(), limits, Arc::new(Moment::now));
    tokio::spawn(tidying);
    let tidying = clips::tidy_regularly(data_dir.to_owned(), Arc::new(Moment::now));
    tokio::spawn(tidying);
    if keep_clips && !all_day {
        eprintln!("no clips are kept, as that needs cat detection all day");
    }
    // Known before the camera is first opened, which it must not be while off.
    let switch = Switch::open(data_dir)?;
    let (camera, cats) = camera.open(pictures.keep_pictures.then_some(data_dir), switch);
    let history = all_day.then(|| History::open(data_dir, Arc::new(Moment::now)));
    let viewers = Viewers::bind(addr, Arc::clone(&camera), cats.clone()).await?;
    if let Some(history) = &history {
        let recorder = keep_clips.then(|| {
            let directory = data_dir.join(clips::DIRECTORY);
            let directory = directory.display();
            eprintln!("keeping a clip of each visit in {directory}");
            Recorder::new(camera, viewers.clone(), data_dir)
        });
        let announcing = visits::announce(cats, notifier.clone(), history.clone(), recorder);
        tokio::spawn(announcing);
    }
    let stopped = async {
        tokio::select! {
            _ = terminated.recv() => Ok(()),
            result = ctrl_c() => result,
            // Whoever started the service then starts it again.
            () = viewers.stopped() => Err(io::Error::other("the video has stopped")),
        }
    };
    let certificate = remote.as_ref().map(Remote::certificate);
    notify_command::listen(data_dir, notifier.clone())?;
    film_command::listen(data_dir, viewers.clone())?;
    admin::listen(
        data_dir,
        access.clone(),
        certificate,
        notifier.clone(),
        history.clone(),
    )?;
    println!("kitty-cam listening on {}://{addr}", origin.scheme());
    let app = router(
        find_asset,
        viewers.clone(),
        access.clone(),
        notifier,
        history,
    );
    match remote {
        Some(remote) => {
            remote
                .serve(listener, app, access, viewers.clone(), stopped)
                .await
        }
        None => tokio::select! {
            result = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()) => result,
            result = stopped => result,
        },
    }
}
