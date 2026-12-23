//! A home router to test with, listening only on this machine.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use tokio::{
    net::{TcpListener, UdpSocket},
    task::AbortHandle,
};

const DESCRIPTION: &str = r#"<root><device><serviceList><service>
    <serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>
    <SCPDURL>/schema</SCPDURL><controlURL>/control</controlURL>
    </service></serviceList></device></root>"#;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    pub protocol: String,
    pub port: String,
    pub client: String,
    pub client_port: String,
    pub description: String,
    pub lease: String,
}

#[derive(Default)]
pub struct Settings {
    pub mappings: Vec<Mapping>,
    pub only_permanent_leases: bool,
    website: Option<(SocketAddr, AbortHandle)>,
}

#[derive(Clone, Default)]
pub struct FakeGateway(Arc<Mutex<Settings>>);

impl FakeGateway {
    /// Returns the gateway and where to search for it.
    pub async fn start() -> (Self, SocketAddr) {
        let gateway = Self::default();
        gateway.change_address().await;
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        tokio::spawn(answer_searches(socket, gateway.clone()));
        (gateway, address)
    }

    pub fn settings(&self) -> MutexGuard<'_, Settings> {
        self.0.lock().unwrap()
    }

    /// Moves the website that controls the gateway, as if the gateway had restarted.
    pub async fn change_address(&self) {
        let app = Router::new()
            .route("/description", get(DESCRIPTION))
            .route("/schema", get(schema))
            .route("/control", post(control))
            .with_state(self.clone());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let serving = tokio::spawn(async move { axum::serve(listener, app).await });
        let new = Some((address, serving.abort_handle()));
        if let Some((_, old)) = std::mem::replace(&mut self.settings().website, new) {
            old.abort();
        }
    }
}

async fn answer_searches(socket: UdpSocket, gateway: FakeGateway) {
    let mut buffer = [0; 1000];
    loop {
        let (_, from) = socket.recv_from(&mut buffer).await.unwrap();
        let website = gateway.settings().website.as_ref().unwrap().0;
        let answer = format!("HTTP/1.1 200 OK\r\nLOCATION: http://{website}/description\r\n\r\n");
        socket.send_to(answer.as_bytes(), from).await.unwrap();
    }
}

async fn schema() -> String {
    let add = [
        "NewRemoteHost",
        "NewExternalPort",
        "NewProtocol",
        "NewInternalPort",
        "NewInternalClient",
        "NewEnabled",
        "NewPortMappingDescription",
        "NewLeaseDuration",
    ];
    let delete = ["NewRemoteHost", "NewExternalPort", "NewProtocol"];
    let action = |name: &str, arguments: &[&str]| {
        let arguments: String = arguments
            .iter()
            .map(|name| {
                format!("<argument><name>{name}</name><direction>in</direction></argument>")
            })
            .collect();
        format!("<action><name>{name}</name><argumentList>{arguments}</argumentList></action>")
    };
    format!(
        "<scpd><actionList>{}{}</actionList></scpd>",
        action("AddPortMapping", &add),
        action("DeletePortMapping", &delete)
    )
}

async fn control(
    State(gateway): State<FakeGateway>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, String) {
    let action = headers["soapaction"].to_str().unwrap().trim_matches('"');
    let action = action.split_once('#').unwrap().1;
    let result = match action {
        "AddPortMapping" => gateway.settings().add(&body),
        "DeletePortMapping" => gateway.settings().delete(&body),
        "GetGenericPortMappingEntry" => gateway.settings().list(&body),
        _ => Err(401),
    };
    let (status, content) = match result {
        Ok(fields) => (
            StatusCode::OK,
            format!("<{action}Response>{fields}</{action}Response>"),
        ),
        Err(code) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!(
                "<Fault><detail><UPnPError><errorCode>{code}</errorCode>\
                 <errorDescription>No</errorDescription></UPnPError></detail></Fault>"
            ),
        ),
    };
    let envelope = format!("<Envelope><Body>{content}</Body></Envelope>");
    (status, envelope)
}

/// Either the answer's fields or a UPnP error code.
type Answer = Result<String, u16>;

impl Settings {
    fn add(&mut self, request: &str) -> Answer {
        let new = Mapping {
            protocol: field(request, "NewProtocol"),
            port: field(request, "NewExternalPort"),
            client: field(request, "NewInternalClient"),
            client_port: field(request, "NewInternalPort"),
            description: field(request, "NewPortMappingDescription"),
            lease: field(request, "NewLeaseDuration"),
        };
        if self.only_permanent_leases && new.lease != "0" {
            return Err(725);
        }
        match self.position(&new.protocol, &new.port) {
            Some(index) if self.mappings[index].client != new.client => return Err(718),
            Some(index) => self.mappings[index] = new,
            None => self.mappings.push(new),
        }
        Ok(String::new())
    }

    fn delete(&mut self, request: &str) -> Answer {
        let (protocol, port) = (
            field(request, "NewProtocol"),
            field(request, "NewExternalPort"),
        );
        let index = self.position(&protocol, &port).ok_or(714_u16)?;
        self.mappings.remove(index);
        Ok(String::new())
    }

    fn list(&self, request: &str) -> Answer {
        let index: usize = field(request, "NewPortMappingIndex").parse().unwrap();
        let mapping = self.mappings.get(index).ok_or(713_u16)?;
        Ok(format!(
            "<NewRemoteHost></NewRemoteHost>\
             <NewExternalPort>{}</NewExternalPort>\
             <NewProtocol>{}</NewProtocol>\
             <NewInternalPort>{}</NewInternalPort>\
             <NewInternalClient>{}</NewInternalClient>\
             <NewEnabled>1</NewEnabled>\
             <NewPortMappingDescription>{}</NewPortMappingDescription>\
             <NewLeaseDuration>{}</NewLeaseDuration>",
            mapping.port,
            mapping.protocol,
            mapping.client_port,
            mapping.client,
            mapping.description,
            mapping.lease
        ))
    }

    fn position(&self, protocol: &str, port: &str) -> Option<usize> {
        self.mappings
            .iter()
            .position(|mapping| mapping.protocol == protocol && mapping.port == port)
    }
}

fn field(request: &str, name: &str) -> String {
    let (_, rest) = request.split_once(&format!("<{name}>")).unwrap();
    rest.split_once("</").unwrap().0.to_owned()
}
