use super::{CdpClient, CdpError, CdpTransport, PipeTransport};
use serde_json::json;
use std::collections::VecDeque;
use std::io::{BufReader, Cursor};
use std::time::{Duration, Instant};

struct FakeTransport {
    sent: Vec<String>,
    incoming: VecDeque<Result<String, CdpError>>,
}

impl FakeTransport {
    fn new(incoming: Vec<Result<String, CdpError>>) -> Self {
        Self {
            sent: Vec::new(),
            incoming: incoming.into(),
        }
    }
}

impl CdpTransport for FakeTransport {
    fn send_frame(&mut self, json: &str) -> Result<(), CdpError> {
        self.sent.push(json.to_string());
        Ok(())
    }

    fn recv_frame(&mut self, _deadline: Instant) -> Result<String, CdpError> {
        self.incoming.pop_front().unwrap_or(Err(CdpError::Closed))
    }
}

#[test]
fn pipe_transport_nul_framing_and_eof() {
    let input = b"{\"id\":1}\0{\"id\":2}\0";
    let mut t = PipeTransport::new(Vec::new(), BufReader::new(Cursor::new(input.as_slice())));
    let deadline = Instant::now() + Duration::from_secs(5);

    t.send_frame("{\"a\":1}").unwrap();
    t.send_frame("{\"b\":2}").unwrap();
    assert_eq!(t.recv_frame(deadline).unwrap(), "{\"id\":1}");
    assert_eq!(t.recv_frame(deadline).unwrap(), "{\"id\":2}");
    assert!(matches!(t.recv_frame(deadline), Err(CdpError::Closed)));

    let (written, _) = t.into_inner();
    assert_eq!(written, b"{\"a\":1}\0{\"b\":2}\0");
}

#[test]
fn pipe_transport_rejects_embedded_nul() {
    let mut t = PipeTransport::new(Vec::new(), BufReader::new(Cursor::new(&b"no-nul"[..])))
        .with_max_frame_bytes(32);
    let err = t.send_frame("{\"a\":\"\0\"}").unwrap_err();
    assert!(matches!(err, CdpError::Protocol(_)));
    assert!(err.to_string().contains("cdp protocol error"));

    let err_len = t.send_frame(&"a".repeat(40)).unwrap_err();
    assert!(matches!(err_len, CdpError::Protocol(_)));

    let err_trunc = t
        .recv_frame(Instant::now() + Duration::from_secs(5))
        .unwrap_err();
    assert!(matches!(err_trunc, CdpError::Protocol(_)));

    let err_timeout = t
        .recv_frame(Instant::now() - Duration::from_secs(1))
        .unwrap_err();
    assert!(matches!(err_timeout, CdpError::Timeout));
    assert!(err_timeout.to_string().contains("timed out"));

    let (written, _) = t.into_inner();
    assert!(written.is_empty());
}

#[test]
fn client_buffers_events_and_matches_responses() {
    let transport = FakeTransport::new(vec![
        Ok(
            r#"{"method":"Network.responseReceived","params":{"status":200},"sessionId":"t1"}"#
                .into(),
        ),
        Ok(r#"{"method":"Network.loadingFinished","params":{"requestId":"r1"}}"#.into()),
        Ok(r#"{"id":1,"result":{"ok":true}}"#.into()),
        Ok(r#"{"id":2,"error":{"code":-32000,"message":"boom"}}"#.into()),
    ]);
    let mut client = CdpClient::new(transport).with_max_events(1);

    let res1 = client
        .call(
            "Target.getTargets",
            json!({}),
            Some("t1"),
            Duration::from_secs(2),
        )
        .unwrap();
    assert_eq!(res1, json!({"ok": true}));
    assert_eq!(client.dropped_events(), 1);

    let events = client.drain_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].method, "Network.loadingFinished");
    assert!(client.drain_events().is_empty());

    let err2 = client
        .call("Runtime.evaluate", json!({}), None, Duration::from_secs(2))
        .unwrap_err();
    assert!(matches!(err2, CdpError::Remote { code: -32000, .. }));
    assert!(err2.to_string().contains("boom"));
}

#[test]
fn client_returns_protocol_error_on_invalid_json() {
    let transport = FakeTransport::new(vec![Ok("{bad".into())]);
    let mut client = CdpClient::new(transport);
    let err = client
        .call("Target.getTargets", json!({}), None, Duration::from_secs(2))
        .unwrap_err();
    assert!(matches!(err, CdpError::Protocol(_)));
}

#[test]
fn fd_pipe_deadlines_and_incremental_limit() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let (a, mut b) = UnixStream::pair().unwrap();
    let mut t = super::FdPipeTransport::new(a.try_clone().unwrap().into(), a.into())
        .unwrap()
        .with_max_frame_bytes(3);
    assert!(matches!(
        t.recv_frame(Instant::now() + Duration::from_millis(10)),
        Err(CdpError::Timeout)
    ));
    b.write_all(b"abcd").unwrap();
    assert!(matches!(
        t.recv_frame(Instant::now() + Duration::from_secs(1)),
        Err(CdpError::Protocol(_))
    ));
}

#[test]
fn fd_pipe_write_timeout_and_frame_errors() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let (a, mut b) = UnixStream::pair().unwrap();
    let mut t = super::FdPipeTransport::new(a.try_clone().unwrap().into(), a.into()).unwrap();
    t.send_frame("hello").unwrap();
    let mut read = [0; 6];
    std::io::Read::read_exact(&mut b, &mut read).unwrap();
    assert_eq!(&read, b"hello\0");
    b.write_all(b"ok\0").unwrap();
    assert_eq!(
        t.recv_frame(Instant::now() + Duration::from_secs(1))
            .unwrap(),
        "ok"
    );
    b.write_all(b"\xff\0").unwrap();
    assert!(matches!(
        t.recv_frame(Instant::now() + Duration::from_secs(1)),
        Err(CdpError::Protocol(_))
    ));
    assert!(matches!(t.send_frame("a\0b"), Err(CdpError::Protocol(_))));
    let large = "x".repeat(super::MAX_FRAME_BYTES + 1);
    assert!(matches!(t.send_frame(&large), Err(CdpError::Protocol(_))));
    let large = "x".repeat(4 * 1024 * 1024);
    assert!(matches!(
        t.send_frame_until(&large, Instant::now() + Duration::from_millis(20)),
        Err(CdpError::Timeout)
    ));
    drop(b);
    assert!(matches!(
        t.recv_frame(Instant::now() + Duration::from_secs(1)),
        Err(CdpError::Closed)
    ));
}

#[test]
fn shared_pipe_routes_reversed_responses_and_session_events() {
    use super::SharedPipeTransport;
    let response = |v: serde_json::Value| Ok(v.to_string());
    let input = vec![
        response(json!({"method":"eventB","sessionId":"b","params":{}})),
        response(json!({"id":2,"result":{"page":"b"}})),
        response(json!({"method":"eventA","sessionId":"a","params":{}})),
        response(json!({"id":1,"result":{"page":"a"}})),
    ];
    let mut a = SharedPipeTransport::new(FakeTransport::new(input));
    let mut b = a.fork();
    let deadline = Instant::now() + Duration::from_secs(1);
    a.send_frame(r#"{"id":1,"sessionId":"a","method":"test"}"#)
        .unwrap();
    b.send_frame(r#"{"id":1,"sessionId":"b","method":"test"}"#)
        .unwrap();
    let parse = |v: String| serde_json::from_str::<serde_json::Value>(&v).unwrap();
    assert_eq!(parse(a.recv_frame(deadline).unwrap())["method"], "eventA");
    assert_eq!(
        parse(a.recv_frame(deadline).unwrap()),
        json!({"id":1,"result":{"page":"a"}})
    );
    assert_eq!(parse(b.recv_frame(deadline).unwrap())["method"], "eventB");
    assert_eq!(
        parse(b.recv_frame(deadline).unwrap()),
        json!({"id":1,"result":{"page":"b"}})
    );
    assert!(matches!(a.recv_frame(deadline), Err(CdpError::Protocol(_))));
    assert!(matches!(
        a.send_frame("invalid"),
        Err(CdpError::Protocol(_))
    ));
    let mut events = vec![];
    for _ in 0..=super::MAX_EVENT_QUEUE {
        events.push(response(json!({"method":"event","sessionId":"other"})));
    }
    events.push(response(json!({"id":1,"result":{}})));
    let mut shared = SharedPipeTransport::new(FakeTransport::new(events));
    shared.send_frame(r#"{"id":7,"method":"test"}"#).unwrap();
    assert_eq!(parse(shared.recv_frame(deadline).unwrap())["id"], 7);
    assert_eq!(shared.dropped_events(), 1);
}

#[test]
fn fd_pipe_partial_eof_is_protocol_error() {
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    let (a, mut b) = UnixStream::pair().unwrap();
    let mut transport =
        super::FdPipeTransport::new(a.try_clone().unwrap().into(), a.into()).unwrap();
    b.write_all(b"partial").unwrap();
    drop(b);
    assert!(
        matches!(transport.recv_frame(Instant::now()+Duration::from_secs(1)),Err(CdpError::Protocol(reason)) if reason.contains("truncated"))
    );
}

#[test]
fn fd_pipe_send_to_closed_peer_is_closed() {
    use std::os::unix::net::UnixStream;
    let (a, b) = UnixStream::pair().unwrap();
    let mut transport =
        super::FdPipeTransport::new(a.try_clone().unwrap().into(), a.into()).unwrap();
    drop(b);
    assert!(matches!(
        transport.send_frame_until("test", Instant::now() + Duration::from_secs(1)),
        Err(CdpError::Closed)
    ));
}

#[test]
fn pipe_disconnect_errors_match_eof_semantics() {
    use std::io::{Error, ErrorKind};
    for kind in [ErrorKind::ConnectionReset, ErrorKind::BrokenPipe] {
        assert!(matches!(
            super::pipe_io_error(Error::from(kind), false),
            CdpError::Closed
        ));
        assert!(
            matches!(super::pipe_io_error(Error::from(kind), true), CdpError::Protocol(reason) if reason.contains("truncated"))
        );
    }
    for partial in [false, true] {
        assert!(
            matches!(super::pipe_io_error(Error::from(ErrorKind::PermissionDenied), partial), CdpError::Io(error) if error.kind()==ErrorKind::PermissionDenied)
        );
    }
}
