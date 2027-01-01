// Tiny platform regression for the fixture (no application compile).
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

#[test]
fn accepted_fixture_socket_waits_for_delayed_request_header() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let (accepted, then_write) = channel();
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).unwrap();
        then_write.recv_timeout(Duration::from_secs(3)).unwrap();
        thread::sleep(Duration::from_millis(60));
        stream.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("accept fixture: {e}"),
        }
    };
    // Confirm the old fixture's Winsock behavior before allowing any bytes.
    #[cfg(windows)]
    {
        stream
            .set_read_timeout(Some(Duration::from_millis(150)))
            .unwrap();
        assert_eq!(
            stream.read(&mut [0]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
    // Same explicit mode as the actual HTTP inspection fixture.
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    accepted.send(()).unwrap();
    let mut header = Vec::new();
    let mut byte = [0];
    while !header.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        header.push(byte[0]);
    }
    assert_eq!(header, b"GET / HTTP/1.1\r\n\r\n");
    client.join().unwrap();
}
