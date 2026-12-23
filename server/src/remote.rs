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
    domain_name::{keep_updated, parse_update_link, watch_public_ip},
    https::{self, Certificate, LETS_ENCRYPT},
    router_ports::guard,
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
                .map(parse_update_link)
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

/// Keeps the port open on `router` while `wanted`, until `work` is done.
async fn with_open_port<T>(
    router: UpnpRouter,
    wanted: impl Fn() -> bool + Send,
    work: impl Future<Output = T>,
) -> T {
    let result = tokio::select! {
        result = work => result,
        never = guard(router.clone(), PORT, wanted) => match never {},
    };
    let closing = timeout(LONGEST_GOODBYE, router.close_opened()).await;
    if let Err(problem) = closing.unwrap_or_else(|late| Err(late.into())) {
        eprintln!("cannot close port {PORT} on the router: {problem}");
    }
    result
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use tokio::time::sleep;

    use super::*;
    use crate::upnp::fake_gateway;

    const SECOND: Duration = Duration::from_secs(1);

    #[tokio::test]
    async fn the_port_is_open_only_until_the_work_is_done() {
        let (gateway, router) = fake_gateway::start().await;
        let work = async {
            sleep(SECOND).await;
            let mappings = gateway.settings().mappings.clone();
            mappings.into_iter().map(|mapping| mapping.port).collect()
        };
        let open: Vec<String> = with_open_port(router, || true, work).await;
        assert_eq!(open, ["443", "443"]);
        assert_eq!(gateway.settings().mappings, []);
    }

    #[tokio::test]
    async fn a_router_that_stops_answering_cannot_keep_the_service_from_ending() {
        let (gateway, router) = fake_gateway::start().await;
        let work = async {
            sleep(SECOND).await;
            gateway.settings().is_stuck = true;
            Instant::now()
        };
        let done = with_open_port(router, || true, work).await;
        assert!(done.elapsed() < LONGEST_GOODBYE + SECOND);
    }

    #[tokio::test]
    async fn without_open_ports_there_is_nothing_to_wait_for() {
        let (gateway, router) = fake_gateway::start().await;
        gateway.settings().is_stuck = true;
        let work = async {
            sleep(SECOND).await;
            Instant::now()
        };
        let done = with_open_port(router, || true, work).await;
        assert!(done.elapsed() < SECOND);
    }
}
