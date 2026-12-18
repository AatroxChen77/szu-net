//! Loopback-only HTTP fixtures. No portal credentials or DNS required.
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    time::Duration,
};
pub fn server(steps: Vec<(&'static str, &'static str)>) -> (String, std::thread::JoinHandle<()>) {
    let socket = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    socket.set_nonblocking(true).unwrap();
    let task = std::thread::spawn(move || {
        for (expected, body) in steps {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            let mut conn = loop {
                if let Ok((c, _)) = socket.accept() {
                    break c;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "missing local request"
                );
                std::thread::sleep(Duration::from_millis(3));
            };
            // On Winsock accepted sockets inherit nonblocking mode.
            conn.set_nonblocking(false).unwrap();
            conn.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut lines = BufReader::new(&conn).lines();
            let request = lines.next().unwrap().unwrap();
            assert!(request.starts_with("GET ") && request.contains(expected));
            assert!(!request.contains("mock-password"));
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
    });
    (base, task)
}
