//! The service that runs on the Raspberry Pi, and the commands to manage it.

use std::{
    io::{self, Write},
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::SystemTime,
};

use clap::{Parser, Subcommand};
use kittycam::{
    Asset,
    access::Access,
    admin::{self, Command},
    remote::{self, Remote},
    router,
    test_pattern::TestPattern,
    viewers::Viewers,
};
use rust_embed::RustEmbed;
use tokio::{
    net::TcpListener,
    signal::{
        ctrl_c,
        unix::{SignalKind, signal},
    },
};
use url::Url;

#[derive(Parser)]
struct Args {
    /// Where the service keeps the paired phones.
    #[arg(long, default_value = "data")]
    data_dir: PathBuf,
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Run the service.
    Serve {
        /// Address to listen on, with TCP for the app and UDP for video.
        #[arg(long, default_value = "127.0.0.1:8080")]
        addr: SocketAddr,
        /// Address that phones open the app at. Passkeys only work there.
        #[arg(long, default_value = "http://localhost:8080")]
        origin: Url,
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
            remote,
        } => serve(&data_dir, addr, origin, remote),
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

/// Runs until the service is told to stop.
#[tokio::main]
async fn serve(
    data_dir: &Path,
    addr: SocketAddr,
    origin: Url,
    options: remote::Options,
) -> io::Result<()> {
    let mut terminated = signal(SignalKind::terminate())?;
    let stopped = async {
        tokio::select! {
            _ = terminated.recv() => Ok(()),
            result = ctrl_c() => result,
        }
    };
    let remote = Remote::for_origin(&origin, data_dir, options).map_err(io::Error::other)?;
    let listener = TcpListener::bind(addr).await?;
    let addr = listener.local_addr()?;
    let access = Access::open(data_dir, &origin, Arc::new(SystemTime::now))?;
    let viewers = Viewers::bind(addr, Arc::new(TestPattern::start())).await?;
    let certificate = remote.as_ref().map(Remote::certificate);
    admin::listen(data_dir, access.clone(), origin, certificate)?;
    println!("kitty-cam listening on {addr}");
    let app = router(find_asset, viewers.clone(), access.clone());
    match remote {
        Some(remote) => remote.serve(listener, app, access, viewers, stopped).await,
        None => tokio::select! {
            result = axum::serve(listener, app) => result,
            result = stopped => result,
        },
    }
}
