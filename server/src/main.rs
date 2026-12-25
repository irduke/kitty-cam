//! The service that runs on the Raspberry Pi, and the commands to manage it.

use std::{
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};

use clap::{Parser, Subcommand};
use kittycam::{
    Asset,
    access::{Access, Moment},
    admin::{self, Command},
    camera::Camera,
    gstreamer_camera::{self, Rotation, Source},
    remote::{self, Remote},
    router, test_pattern,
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
    #[arg(long, env = "KITTYCAM_DATA_DIR", default_value = "/var/lib/kittycam")]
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
        remote: remote::Options,
    },
    /// Show a QR code that pairs a new phone.
    Pair,
    /// List the paired phones.
    Phones,
    /// Lock out a lost phone at once.
    Revoke { name: String },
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
}

impl CameraOptions {
    fn open(self) -> Arc<dyn Camera> {
        match self.camera {
            Some(source) => Arc::new(gstreamer_camera::start(
                source,
                self.camera_rotation,
                self.camera_frame_rate,
            )),
            None => Arc::new(test_pattern::start()),
        }
    }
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
            remote,
        } => serve(&data_dir, addr, &origin, camera, remote),
        Task::Pair => command(&data_dir, &Command::Pair),
        Task::Phones => command(&data_dir, &Command::Phones),
        Task::Revoke { name } => command(&data_dir, &Command::Revoke { name }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn command(data_dir: &Path, command: &Command) -> io::Result<()> {
    let reply = admin::send(data_dir, command)?;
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
    options: remote::Options,
) -> io::Result<()> {
    let mut terminated = signal(SignalKind::terminate())?;
    let remote =
        Remote::for_origin(origin, addr.port(), data_dir, options).map_err(io::Error::other)?;
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let access = Access::open(data_dir, origin, Arc::new(Moment::now))?;
    let (_, no_cats) = watch::channel(vec![]);
    let viewers = Viewers::bind(addr, camera.open(), no_cats).await?;
    let stopped = async {
        tokio::select! {
            _ = terminated.recv() => Ok(()),
            result = ctrl_c() => result,
            // Whoever started the service then starts it again.
            () = viewers.stopped() => Err(io::Error::other("the video has stopped")),
        }
    };
    let certificate = remote.as_ref().map(Remote::certificate);
    admin::listen(data_dir, access.clone(), certificate)?;
    println!("kitty-cam listening on {}://{addr}", origin.scheme());
    let app = router(find_asset, viewers.clone(), access.clone());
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
