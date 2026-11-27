//! `ChatServer` started inside the test (real TCP, no child process): what a
//! child process cannot show easily, a graceful shutdown.

use crate::support::*;
use chat_protocol::{ByeReason, Down};
use chat_server::ChatServer;
use chat_server::config::{LivenessConfig, ServerConfig};

#[tokio::test(flavor = "multi_thread")]
async fn shutdown_says_bye_to_every_client() {
    let config = ServerConfig { listen: "127.0.0.1:0".into(), liveness: LivenessConfig { interval_ms: INTERVAL_MS, misses: MISSES }, ..ServerConfig::default() };
    let server = ChatServer::start(config, &|_| None).await.unwrap();
    let addr = server.local_addr().to_string();
    let mut a = Client::connect(&addr, "a").await;
    let mut b = Client::connect(&addr, "b").await;
    let (room, _) = a.create("r").await;
    b.join(room.id).await;
    assert_eq!(server.directory().lock().members(room.id).len(), 2);
    server.shutdown().await;
    for client in [&mut a, &mut b] {
        let last = client.until_closed().await;
        assert!(last.contains(&Down::Bye { reason: ByeReason::Shutdown }), "{last:?}");
    }
}
