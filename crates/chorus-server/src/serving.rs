//! Answering HTTP until the server is told to stop.

use std::net::SocketAddr;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::info;

/// Answer on `listener` until `stop`. What is being answered then may go on for `wait` and no longer: a song that
/// plays or an open event socket ends when its listener wants, and a container is killed 10 s after it was told to
/// stop, with everything beside the answers still at work.
///
/// # Errors
/// The listener's.
pub async fn until_stopped(
    app: axum::Router,
    listener: TcpListener,
    stop: CancellationToken,
    wait: Duration,
) -> std::io::Result<()> {
    // Connect info gives handlers the TCP peer (the gate trusts only its proxy's address).
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    let served = axum::serve(listener, app).with_graceful_shutdown(stop.clone().cancelled_owned());
    let late = async {
        stop.cancelled().await;
        tokio::time::sleep(wait).await;
    };
    tokio::select! {
        ended = std::future::IntoFuture::into_future(served) => ended,
        () = late => {
            info!("stopping with answers still open");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::routing::get;
    use tokio::io::AsyncWriteExt as _;
    use tokio::sync::Notify;

    use super::*;

    /// 2026-12-25, 04:45: a client was listening, and the server waited for it until it was killed.
    #[tokio::test]
    async fn an_answer_that_never_ends_does_not_hold_the_server() {
        let asked = Arc::new(Notify::new());
        let heard = asked.clone();
        let never = async move || {
            heard.notify_one();
            std::future::pending::<&'static str>().await
        };
        let app = axum::Router::new().route("/", get(never));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let stop = CancellationToken::new();
        let server = tokio::spawn(until_stopped(app, listener, stop.clone(), Duration::from_millis(100)));
        let mut client = tokio::net::TcpStream::connect(at).await.unwrap();
        client.write_all(b"GET / HTTP/1.1\r\nhost: x\r\n\r\n").await.unwrap();
        asked.notified().await;
        stop.cancel();
        let ended = tokio::time::timeout(Duration::from_secs(5), server).await;
        ended.expect("it waited for the client").unwrap().unwrap();
    }
}
