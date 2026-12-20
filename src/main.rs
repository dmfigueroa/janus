#![cfg_attr(not(test), warn(clippy::unwrap_used))]

use std::{
    io::{Read as _, Write as _},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    process::ExitCode,
    time::Duration,
};

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        return if healthcheck().is_some() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let outcome = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime initialization failed: {error}"))
        .and_then(|runtime| {
            runtime
                .block_on(run())
                .map_err(|error| format!("startup failed: {error}"))
        });
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("Janus v2 {message}");
            ExitCode::FAILURE
        }
    }
}

fn healthcheck() -> Option<()> {
    let bind: SocketAddr = std::env::var("JANUS_V2_BIND")
        .unwrap_or_else(|_| "127.0.0.1:3001".into())
        .parse()
        .ok()?;
    let probe = match bind.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), bind.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), bind.port())
        }
        _ => bind,
    };
    let timeout = Duration::from_millis(1500);
    let mut stream = TcpStream::connect_timeout(&probe, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    write!(
        stream,
        "GET /health/live HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        probe.port()
    )
    .ok()?;
    let mut header = [0u8; 32];
    let read = stream.read(&mut header).ok()?;
    let status = &header[..read];
    (status.starts_with(b"HTTP/1.1 200") || status.starts_with(b"HTTP/1.0 200")).then_some(())
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let address: SocketAddr = std::env::var("JANUS_V2_BIND")
        .unwrap_or_else(|_| "127.0.0.1:3001".into())
        .parse()?;
    let path = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is required")?;
    let database = janus_v2::open_database(std::path::Path::new(&path)).await?;
    if std::env::var("SEED_ON_STARTUP").is_ok_and(|value| value == "true") {
        match janus_v2::seed_preview(&database).await? {
            janus_v2::SeedOutcome::Skipped {
                existing_watchlists,
            } => {
                eprintln!("Seed skipped: {existing_watchlists} watchlist(s) already present.");
            }
            janus_v2::SeedOutcome::Seeded(watchlists) => {
                eprintln!("Seeded {} watchlist(s):", watchlists.len());
                for watchlist in watchlists {
                    eprintln!(
                        "- {} (id {}, {} items)",
                        watchlist.name, watchlist.id, watchlist.item_count
                    );
                }
            }
        }
    }
    let listener = tokio::net::TcpListener::bind(address).await?;
    eprintln!(
        "Janus v2 listening on {}; database compatibility validated",
        listener.local_addr()?
    );
    axum::serve(listener, janus_v2::database_router(database))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    eprintln!("Janus v2 shutdown complete");
    Ok(())
}

async fn shutdown_signal() {
    let interrupt = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            eprintln!("Janus v2 failed to listen for interrupt: {error}");
        }
    };
    #[cfg(unix)]
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut terminate) => tokio::select! { _ = interrupt => {}, _ = terminate.recv() => {} },
        Err(error) => {
            eprintln!("Janus v2 failed to listen for SIGTERM: {error}");
            interrupt.await;
        }
    }
    #[cfg(not(unix))]
    interrupt.await;
    eprintln!("Janus v2 shutdown signaled");
}
