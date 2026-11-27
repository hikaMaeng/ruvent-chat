//! The worker and the proxy started inside the test over an engine in this
//! process (SDK `Local`), real TCP toward the clients: what child processes
//! cannot show easily, a graceful proxy shutdown and the worker cleaning up
//! after it.

use crate::support::*;
use chat_protocol::{ByeReason, Down};
use chat_server::config::{LivenessConfig, ProxyConfig, WorkerConfig};
use chat_server::proxy::ChatProxy;
use chat_server::worker::ChatWorker;
use ruvent::{Engine, EngineConfig};
use ruvent_client::link::Local;
use ruvent_client::servers::Servers;
use std::sync::Arc;
use std::time::Instant;

pub struct InProcess {
    pub engine: Engine,
    pub worker: ChatWorker,
    pub proxy: ChatProxy,
    pub addr: String,
}

impl InProcess {
    pub async fn start() -> InProcess {
        let engine = Engine::volatile(EngineConfig::default()).await;
        let local = Arc::new(Local::new());
        local.insert("engine", engine.clone());
        let servers = Servers::new(["engine"]);
        let worker_config = WorkerConfig { liveness: LivenessConfig { interval_ms: INTERVAL_MS, misses: MISSES }, ..WorkerConfig::default() };
        let worker = ChatWorker::start(&worker_config, local.clone(), &servers);
        let proxy_config = ProxyConfig { listen: "127.0.0.1:0".into(), ..ProxyConfig::default() };
        let proxy = ChatProxy::start(&proxy_config, local, &servers).await.unwrap();
        let addr = proxy.local_addr().to_string();
        InProcess { engine, worker, proxy, addr }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proxy_shutdown_says_bye_and_the_worker_then_removes_its_clients() {
    let InProcess { engine, worker, proxy, addr } = InProcess::start().await;
    let mut a = Client::connect(&addr, "a").await;
    let mut b = Client::connect(&addr, "b").await;
    let (room, _) = a.create("r").await;
    b.join(room.id).await;
    let directory = worker.directory();
    assert_eq!(directory.lock().members(room.id).len(), 2);

    let stopped = Instant::now();
    proxy.shutdown().await;
    for client in [&mut a, &mut b] {
        let last = client.until_closed().await;
        assert!(last.contains(&Down::Bye { reason: ByeReason::Shutdown }), "{last:?}");
    }
    // The proxy said nothing to the worker; its missing `alive`s do.
    while directory.lock().connected() > 0 {
        assert!(stopped.elapsed() < WAIT, "the worker kept the stopped proxy's clients");
        tokio::time::sleep(std::time::Duration::from_millis(INTERVAL_MS / 4)).await;
    }
    assert!(directory.lock().rooms().is_empty(), "the emptied room went with them");
    assert_eq!(directory.lock().proxies(), 0);
    worker.shutdown().await;
    let _ = engine.shutdown().await;
}
