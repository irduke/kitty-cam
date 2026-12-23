//! Lets phones in from anywhere, with a certificate, a domain name that follows the home's
//! address, and open ports on the router.

use std::{io, path::Path, sync::Arc, time::Duration};

use axum::Router as App;
use clap::{Args, ValueEnum};
use futures_util::future::OptionFuture;
use tokio::{net::TcpListener, time::timeout};
use url::Url;

use crate::{
    access::Access,
    domain_name::{keep_updated, watch_public_ip},
    https::{self, Certificate, LETS_ENCRYPT},
    router_ports::{Router, close, guard},
    serving::Serving,
    upnp::UpnpRouter,
    viewers::Viewers,
};

/// The usual port for https, and also where phones expect the video.
const PORT: u16 = 443;
const LONGEST_GOODBYE: Duration = Duration::from_secs(5);

/// The settings that only matter for an https address.
#[derive(Args)]
pub struct Options {
    /// Link from your domain provider that points the name at your home. It is secret, so set it
    /// in the environment, where other users of this machine cannot see it.
    #[arg(long, env = "KITTYCAM_UPDATE_LINK", hide_env_values = true)]
    update_link: Option<String>,
    /// How port 443 on the home router is opened.
    #[arg(long, env = "KITTYCAM_ROUTER", default_value = "upnp")]
    router: RouterControl,
    /// Directory link of the authority that gives out the certificate.
    #[arg(long, env = "KITTYCAM_ACME_DIRECTORY", default_value = LETS_ENCRYPT)]
    acme_directory: String,
}

#[derive(Clone, Copy, ValueEnum)]
enum RouterControl {
    /// By itself, while a pairing code is live or a phone is paired.
    Upnp,
    /// By you, in the router's settings.
    Manual,
}

/// A service that phones reach over the internet.
pub struct Remote {
    https: https::Settings,
    update_link: Option<Url>,
    router: RouterControl,
}

impl Remote {
    /// Returns nothing if `origin` only works on this machine, and an error if it is not safe.
    pub fn for_origin(
        origin: &Url,
        data_dir: &Path,
        options: Options,
    ) -> Result<Option<Self>, String> {
        let Serving::Https { domain } = Serving::from_origin(origin)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            https: https::Settings {
                authority: options.acme_directory,
                ..https::Settings::new(domain, data_dir.to_owned())
            },
            update_link: options
                .update_link
                .as_deref()
                .map(secret_link)
                .transpose()?,
            router: options.router,
        }))
    }

    pub fn certificate(&self) -> Arc<Certificate> {
        Arc::clone(&self.https.certificate)
    }

    /// Serves `app` until `stopped`, and then closes the ports on the router.
    pub async fn serve(
        self,
        listener: TcpListener,
        app: App,
        access: Access,
        viewers: Viewers,
        stopped: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()> {
        let router = match self.router {
            RouterControl::Upnp => Some(UpnpRouter::default()),
            RouterControl::Manual => None,
        };
        let wanted = move || access.expects_visitors();
        let domain = self.https.domain.clone();
        let name = async {
            tokio::join!(
                OptionFuture::from(self.update_link.map(keep_updated)),
                watch_public_ip(domain, |ip| viewers.set_public_ip(Some(ip.into()))),
            )
        };
        let serving = https::serve(listener, app, self.https, wanted.clone());
        let work = async {
            tokio::select! {
                result = serving => result,
                result = stopped => result,
                _ = name => Ok(()),
            }
        };
        match router {
            Some(router) => with_open_port(router, wanted, work).await,
            None => work.await,
        }
    }
}

/// Never quotes the link, not even one with a typo.
fn secret_link(typed: &str) -> Result<Url, String> {
    match Url::parse(typed) {
        Ok(link) if link.scheme() == "https" => Ok(link),
        Ok(_) => Err("the update link must start with https, to keep it secret".into()),
        Err(problem) => Err(format!("the update link is not usable: {problem}")),
    }
}

/// Keeps the port open on `router` while `wanted`, until `work` is done.
async fn with_open_port<T>(
    router: impl Router + Clone,
    wanted: impl Fn() -> bool + Send,
    work: impl Future<Output = T>,
) -> T {
    let result = tokio::select! {
        result = work => result,
        never = guard(router.clone(), PORT, wanted) => match never {},
    };
    let closing = timeout(LONGEST_GOODBYE, close(&router, PORT)).await;
    if let Err(problem) = closing.unwrap_or_else(|late| Err(late.into())) {
        eprintln!("cannot close port {PORT} on the router: {problem}");
    }
    result
}

#[cfg(test)]
mod tests {
    use std::{
        future::pending,
        sync::{Mutex, MutexGuard},
    };

    use tokio::time::{Instant, sleep};

    use super::*;
    use crate::router_ports::Protocol::{self, Tcp, Udp};

    #[derive(Clone, Default)]
    struct FakeRouter {
        open: Arc<Mutex<Vec<Protocol>>>,
        is_stuck: bool,
    }

    impl FakeRouter {
        fn ports(&self) -> MutexGuard<'_, Vec<Protocol>> {
            self.open.lock().unwrap()
        }

        async fn answer(&self) -> io::Result<()> {
            match self.is_stuck {
                true => pending().await,
                false => Ok(()),
            }
        }
    }

    impl Router for FakeRouter {
        async fn open(&self, protocol: Protocol, port: u16, _: Duration) -> io::Result<()> {
            assert_eq!(port, 443);
            self.ports().push(protocol);
            self.answer().await
        }

        async fn close(&self, protocol: Protocol, port: u16) -> io::Result<()> {
            assert_eq!(port, 443);
            self.ports().retain(|open| *open != protocol);
            self.answer().await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_port_is_open_only_until_the_work_is_done() {
        let router = FakeRouter::default();
        let work = async {
            sleep(Duration::from_secs(1)).await;
            assert_eq!(*router.ports(), [Tcp, Udp]);
            "done"
        };
        assert_eq!(with_open_port(router.clone(), || true, work).await, "done");
        assert_eq!(*router.ports(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_router_that_does_not_answer_cannot_stop_the_service_from_ending() {
        let router = FakeRouter {
            is_stuck: true,
            ..FakeRouter::default()
        };
        let started = Instant::now();
        with_open_port(router, || true, sleep(Duration::from_secs(1))).await;
        assert!(started.elapsed() < Duration::from_secs(10));
    }
}
