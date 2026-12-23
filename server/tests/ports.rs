//! The app and its video share one port number.

use std::{
    io::{BufRead, BufReader, ErrorKind},
    net::{TcpStream, UdpSocket},
    process::{Command, Stdio},
};

use tempfile::TempDir;

#[test]
fn a_port_chosen_by_the_system_is_used_for_video_too() {
    let data = TempDir::new().unwrap();
    let mut service = Command::new(env!("CARGO_BIN_EXE_kittycam"))
        .arg("--data-dir")
        .arg(data.path())
        .args(["serve", "--addr", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut greeting = String::new();
    let output = service.stdout.take().unwrap();
    BufReader::new(output).read_line(&mut greeting).unwrap();
    let address = greeting.trim().rsplit('/').next().unwrap();

    let app = TcpStream::connect(address);
    let video = UdpSocket::bind(address);
    service.kill().unwrap();
    service.wait().unwrap();

    assert!(app.is_ok(), "{greeting}");
    let taken = video.expect_err("video should be using this port").kind();
    assert_eq!(taken, ErrorKind::AddrInUse);
}
