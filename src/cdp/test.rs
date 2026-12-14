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
        Ok(r#"{"method":"Network.responseReceived","params":{"status":200},"sessionId":"t1"}"#
            .into()),
        Ok(r#"{"method":"Network.loadingFinished","params":{"requestId":"r1"}}"#.into()),
        Ok(r#"{"id":1,"result":{"ok":true}}"#.into()),
        Ok(r#"{"id":2,"error":{"code":-32000,"message":"boom"}}"#.into()),
    ]);
    let mut client = CdpClient::new(transport).with_max_events(1);

    let res1 = client
        .call("Target.getTargets", json!({}), Some("t1"), Duration::from_secs(2))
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
