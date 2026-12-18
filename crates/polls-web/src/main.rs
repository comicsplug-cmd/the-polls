//! The Polls — single Rust binary serving the public site, JSON API, Paystack
//! webhook/callback and the admin console. Safe Rust only.
#![forbid(unsafe_code)]

use std::io::Read;
use std::net::SocketAddr;
use std::sync::Arc;

use polls_core::config::Config;
use polls_core::crypto::hash_password;
use polls_service::App;
use polls_web::build_router;
use polls_web::state::WebState;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--hash-password") => return hash_password_command(),
        Some("--backup") => {
            let destination = args
                .next()
                .ok_or("usage: the-polls --backup <destination.sqlite>")?;
            return backup_command(&destination).await;
        }
        Some(other) => {
            return Err(format!("unknown argument: {other}").into());
        }
        None => {}
    }

    let config = Config::from_env();
    config.validate()?;
    for warning in config.warnings() {
        tracing::warn!("{warning}");
    }
    if config.database_url.starts_with("sqlite://./data/") {
        std::fs::create_dir_all("./data")?;
    }

    let db = polls_store::connect(&config.database_url).await?;
    polls_store::migrate(&db).await?;
    polls_store::seed::seed_elections(&db).await?;
    if let Some(hash) = &config.admin_password_hash {
        polls_store::seed::seed_admin(&db, &config.admin_username, hash).await?;
    }

    let app = Arc::new(App::new(db, config.clone()));
    polls_service::workers::spawn(app.clone());
    let state = WebState::new(app);
    let router = build_router(state);

    let address: SocketAddr = config.bind.parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!("The Polls listening on http://{address}");
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

fn hash_password_command() -> Result<(), Box<dyn std::error::Error>> {
    let mut password = String::new();
    std::io::stdin().read_to_string(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.chars().count() < 16 {
        eprintln!("Refusing to hash a password shorter than 16 characters.");
        std::process::exit(2);
    }
    let hash = hash_password(password).map_err(|e| format!("could not hash password: {e}"))?;
    println!("{hash}");
    Ok(())
}

async fn backup_command(destination: &str) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = std::path::Path::new(destination).parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let config = Config::from_env();
    let db = polls_store::connect(&config.database_url).await?;
    polls_store::backup_database(&db, destination).await?;
    println!("backup written to {destination} (integrity_check ok)");
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("install Ctrl+C handler");
    };
    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install signal handler")
            .recv()
            .await;
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
