//! Lets phones in from anywhere, with a certificate, a domain name that follows the home's
//! address, and open ports on the router.

use std::{io, net::IpAddr, path::Path, sync::Arc, time::Duration};

use axum::Router as App;
use clap::{Args, ValueEnum};
use futures_util::future::OptionFuture;
use tokio::{net::TcpListener, time::timeout};
use url::Url;

use crate::{
    access::Access,
    domain_name::{keep_updated, look_up, parse_update_link, watch_public_ip},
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
    /// in the environment, where other users of this machine cannot see it. `{ipv6}` in it stands
    /// for this machine's public IPv6 address. The link is then also called with that left empty,
    /// which suits DuckDNS, but makes some others delete the address.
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
    router: Option<UpnpRouter>,
}

impl Remote {
    /// Returns nothing if `origin` only works on this machine, and an error if it is not safe, or
    /// if `port` is not the one that phones expect. A port of 0 is any that is free, for tests.
    pub fn for_origin(
        origin: &Url,
        port: u16,
        data_dir: &Path,
        options: Options,
    ) -> Result<Option<Self>, String> {
        let Serving::Https { domain } = Serving::from_origin(origin)? else {
            return Ok(None);
        };
        if port != PORT && port != 0 {
            return Err(format!(
                "{origin} needs port {PORT} instead of {port}, because phones expect the video there"
            ));
        }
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
            router: match options.router {
                RouterControl::Upnp => Some(UpnpRouter::default()),
                RouterControl::Manual => None,
            },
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
        let domain = self.https.domain.clone();
        let look_up = || look_up(domain.clone());
        self.serve_at(look_up, listener, app, access, viewers, stopped)
            .await
    }

    /// Serves at the address that `look_up` finds.
    async fn serve_at<Answer>(
        self,
        look_up: impl Fn() -> Answer,
        listener: TcpListener,
        app: App,
        access: Access,
        viewers: Viewers,
        stopped: impl Future<Output = io::Result<()>>,
    ) -> io::Result<()>
    where
        Answer: Future<Output = io::Result<Vec<IpAddr>>>,
    {
        let wanted = move || access.expects_visitors();
        let name = async {
            tokio::join!(
                OptionFuture::from(self.update_link.map(keep_updated)),
                watch_public_ip(look_up, |ip| viewers.set_public_ip(ip.into())),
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
        match self.router {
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
    use std::{future::pending, sync::Mutex, time::Instant};

    use tempfile::TempDir;
    use tokio::{sync::watch, time::sleep};

    use super::*;
    use crate::{access::Moment, pass::Pass, quality::Quality, test_pattern, upnp::fake_gateway};

    const SECOND: Duration = Duration::from_secs(1);

    const OFFER: &str = include_str!("../../api/examples/offer.sdp");

    async fn eventually(check: impl AsyncFn() -> bool) {
        let passes = async {
            while !check().await {
                sleep(Duration::from_millis(50)).await;
            }
        };
        timeout(SECOND * 5, passes).await.expect("it happens soon");
    }

    #[tokio::test]
    async fn phones_find_an_open_port_and_the_public_address_only_while_expected() {
        let (gateway, router) = fake_gateway::start().await;
        let open_ports = || gateway.settings().mappings.len();
        let data = TempDir::new().unwrap();
        let origin: Url = "https://cam.invalid".parse().unwrap();
        let time = Arc::new(Mutex::new(Moment::now()));
        let clock = Arc::clone(&time);
        let clock = Arc::new(move || *clock.lock().unwrap());
        let access = Access::open(data.path(), &origin, clock).unwrap();
        let here = "127.0.0.1:0".parse().unwrap();
        let (_, no_cats) = watch::channel(vec![]);
        let viewers = Viewers::bind(
            here,
            Arc::new(test_pattern::start(Default::default())),
            no_cats,
        );
        let viewers = viewers.await.unwrap();
        let remote = Remote {
            https: https::Settings {
                authority: "https://127.0.0.1:9/directory".into(),
                ..https::Settings::new("cam.invalid".into(), data.path().to_owned())
            },
            update_link: None,
            router: Some(router),
        };
        let listener = TcpListener::bind(here).await.unwrap();
        let look_up = async || Ok(vec!["1.1.1.1".parse().unwrap()]);
        let serving = remote.serve_at(
            look_up,
            listener,
            App::new(),
            access.clone(),
            viewers.clone(),
            pending(),
        );
        let story = async {
            eventually(async || {
                let answer = viewers.watch(OFFER, Quality::High, Pass::new()).await;
                answer.unwrap().contains(" 1.1.1.1 ")
            })
            .await;
            sleep(SECOND).await;
            assert_eq!(open_ports(), 0, "nobody is expected");
            access.new_pairing_code();
            eventually(async || open_ports() == 2).await;
            *time.lock().unwrap() += Duration::from_secs(10 * 60);
            eventually(async || open_ports() == 0).await;
        };
        tokio::select! {
            result = serving => panic!("it must keep serving: {result:?}"),
            () = story => {}
        }
    }

    #[test]
    fn only_the_usual_port_will_do() {
        let options = || Options {
            update_link: None,
            router: RouterControl::Manual,
            acme_directory: LETS_ENCRYPT.into(),
        };
        let away = "https://cam.invalid".parse().unwrap();
        let here = "http://localhost:8080".parse().unwrap();
        let with = |origin, port| Remote::for_origin(origin, port, Path::new("/"), options());
        assert!(with(&away, 443).unwrap().is_some());
        assert!(with(&away, 8443).err().unwrap().contains("443"));
        assert!(with(&here, 8080).unwrap().is_none());
    }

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
