use axum::Router;
use nest_core::{NativeTransport, NestApplicationContext};
use std::{future::Future, net::SocketAddr, pin::Pin, sync::Arc, time::Duration};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

type TransportFuture = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

struct Listener {
    address: SocketAddr,
    stop: CancellationToken,
    task: JoinHandle<std::io::Result<()>>,
}

pub struct McpHttpTransport {
    router: Router,
    address: SocketAddr,
    listener: Arc<Mutex<Option<Listener>>>,
}

impl McpHttpTransport {
    pub fn new(router: Router, address: SocketAddr) -> Self {
        Self {
            router,
            address,
            listener: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn address(&self) -> Option<SocketAddr> {
        self.listener
            .lock()
            .await
            .as_ref()
            .map(|value| value.address)
    }
}

impl NativeTransport for McpHttpTransport {
    fn start(&self, _: NestApplicationContext) -> TransportFuture {
        let (router, address, state) = (self.router.clone(), self.address, self.listener.clone());
        Box::pin(async move {
            let mut state = state.lock().await;
            if state.is_some() {
                return Ok(());
            }
            let listener = TcpListener::bind(address)
                .await
                .map_err(|error| error.to_string())?;
            let address = listener.local_addr().map_err(|error| error.to_string())?;
            let stop = CancellationToken::new();
            let signal = stop.clone();
            let task = tokio::spawn(async move {
                axum::serve(listener, router)
                    .with_graceful_shutdown(signal.cancelled_owned())
                    .await
            });
            *state = Some(Listener {
                address,
                stop,
                task,
            });
            Ok(())
        })
    }

    fn stop(&self) -> TransportFuture {
        let state = self.listener.clone();
        Box::pin(async move {
            let mut state = state.lock().await;
            let Some(mut opened) = state.take() else {
                return Ok(());
            };
            opened.stop.cancel();
            match timeout(Duration::from_secs(5), &mut opened.task).await {
                Ok(result) => result
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string()),
                Err(_) => {
                    opened.task.abort();
                    let _ = opened.task.await;
                    Ok(())
                }
            }
        })
    }
}
