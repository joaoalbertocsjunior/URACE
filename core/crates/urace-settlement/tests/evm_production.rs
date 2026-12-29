//! Sprint 193 — EVM production nonce + receipt + error handling tests.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use urace_settlement::evm::EvmSettlementAdapter;
use urace_settlement::SettlementError;

/// Minimal HTTP/1.0 responder — returns `body` with status 200 and JSON content-type.
fn send_http_response(mut stream: TcpStream, body: &str) {
    let response = format!(
        "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(response.as_bytes()).ok();
}

/// Drain incoming request bytes (required so the client doesn't get connection reset).
fn drain_request(stream: &mut TcpStream) {
    let mut buf = [0u8; 4096];
    stream
        .set_read_timeout(Some(std::time::Duration::from_millis(50)))
        .ok();
    // Read until timeout or close — we don't parse the request, just discard it.
    let _ = stream.read(&mut buf);
}

/// Start a mock JSON-RPC server that serves `responses` in order, one per request.
/// Returns the bound address (`http://127.0.0.1:{port}`).
fn mock_rpc_server(responses: Vec<String>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
    let port = listener.local_addr().unwrap().port();
    let responses = Arc::new(Mutex::new(responses));

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = match stream {
                Ok(s) => s,
                Err(_) => break,
            };
            drain_request(&mut stream);
            let mut guard = responses.lock().unwrap();
            if guard.is_empty() {
                break;
            }
            let body = guard.remove(0);
            drop(guard);
            send_http_response(stream, &body);
        }
    });

    format!("http://127.0.0.1:{port}")
}

#[test]
fn evm_receipt_retry_on_timeout() {
    // First two calls return null (not yet mined); third returns a valid receipt.
    let null_resp = r#"{"jsonrpc":"2.0","result":null,"id":1}"#.to_owned();
    let receipt_resp = r#"{"jsonrpc":"2.0","result":{"transactionHash":"0xabc","blockNumber":"0x1","status":"0x1","contractAddress":null},"id":1}"#.to_owned();

    let rpc_url = mock_rpc_server(vec![null_resp.clone(), null_resp, receipt_resp]);

    let result = EvmSettlementAdapter::poll_receipt_with_retry(&rpc_url, "0xabc", 3, 10);
    assert!(
        result.is_ok(),
        "expected receipt on third attempt, got: {:?}",
        result
    );
    let receipt = result.unwrap();
    assert_eq!(
        receipt["transactionHash"].as_str().unwrap(),
        "0xabc",
        "receipt tx hash must match"
    );
}

#[test]
fn evm_receipt_retry_exhausted_returns_timeout_error() {
    // All three attempts return null — should get ReceiptTimeout.
    let null_resp = r#"{"jsonrpc":"2.0","result":null,"id":1}"#.to_owned();
    let rpc_url = mock_rpc_server(vec![null_resp.clone(), null_resp.clone(), null_resp]);

    let result = EvmSettlementAdapter::poll_receipt_with_retry(&rpc_url, "0xdeadbeef", 3, 10);
    assert!(
        matches!(result, Err(SettlementError::ReceiptTimeout { .. })),
        "expected ReceiptTimeout, got: {:?}",
        result
    );
}

#[test]
fn estimate_gas_price_fallback_on_unreachable_rpc() {
    // Pointing at a port with nothing listening — should fall back to default (20 Gwei).
    let gwei = EvmSettlementAdapter::estimate_gas_price("http://127.0.0.1:1");
    assert!(
        gwei >= 1,
        "gas price must be positive even on fallback, got {gwei}"
    );
}

#[test]
fn estimate_gas_price_parses_hex_with_buffer() {
    // Mock returns 10 Gwei (10 * 1e9 = 0x2540BE400).
    let resp = r#"{"jsonrpc":"2.0","result":"0x2540BE400","id":1}"#.to_owned();
    let rpc_url = mock_rpc_server(vec![resp]);

    let gwei = EvmSettlementAdapter::estimate_gas_price(&rpc_url);
    // 10 Gwei * 110% = 11 Gwei
    assert_eq!(gwei, 11, "10 Gwei + 10% buffer = 11 Gwei, got {gwei}");
}
