#![cfg_attr(not(test), warn(clippy::unwrap_used))]

use std::{
    future::Future,
    io::{Read as _, Write as _},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    process::ExitCode,
    time::Duration,
};

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        return run_healthcheck();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Janus v2 runtime initialization failed: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Janus v2 startup failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_healthcheck() -> ExitCode {
    let bind: SocketAddr = match std::env::var("JANUS_V2_BIND")
        .unwrap_or_else(|_| "127.0.0.1:3001".into())
        .parse()
    {
        Ok(address) => address,
        Err(_) => return ExitCode::FAILURE,
    };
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
    let Ok(mut stream) = TcpStream::connect_timeout(&probe, timeout) else {
        return ExitCode::FAILURE;
    };
    if stream.set_read_timeout(Some(timeout)).is_err()
        || stream.set_write_timeout(Some(timeout)).is_err()
    {
        return ExitCode::FAILURE;
    }
    let request = format!(
        "GET /health/live HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        probe.port()
    );
    if stream.write_all(request.as_bytes()).is_err() {
        return ExitCode::FAILURE;
    }
    let mut header = [0u8; 32];
    let Ok(read) = stream.read(&mut header) else {
        return ExitCode::FAILURE;
    };
    let status_line = &header[..read];
    if status_line.starts_with(b"HTTP/1.1 200") || status_line.starts_with(b"HTTP/1.0 200") {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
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
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        listen_for_shutdown(interrupt).await;
    }
    #[cfg(not(unix))]
    {
        if let Err(error) = interrupt.await {
            eprintln!("Janus v2 failed to listen for interrupt: {error}");
        }
    }
    eprintln!("Janus v2 shutdown signaled");
}

#[cfg(unix)]
async fn listen_for_shutdown(interrupt: impl Future<Output = std::io::Result<()>>) {
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(mut terminate) => {
            tokio::select! {
                result = interrupt => {
                    if let Err(error) = result {
                        eprintln!("Janus v2 failed to listen for interrupt: {error}");
                    }
                }
                _ = terminate.recv() => {}
            }
        }
        Err(error) => {
            eprintln!("Janus v2 failed to listen for SIGTERM: {error}");
            if let Err(interrupt_error) = interrupt.await {
                eprintln!("Janus v2 failed to listen for interrupt: {interrupt_error}");
            }
        }
    }
}
