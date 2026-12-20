use axum::{
    Extension, Router,
    extract::{DefaultBodyLimit, Request},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use hamster_auth::User;
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, net::SocketAddr, path::PathBuf};
use tower_http::services::ServeDir;

async fn admin(
    Extension(user): Extension<User>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !user.is_admin {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(request).await)
}

fn app(pool: PgPool, assets: PathBuf) -> Router {
    let protected = hamster_movies::router()
        .merge(hamster_tv::router())
        .merge(hamster_books::router())
        .merge(hamster_music::router())
        .merge(hamster_scanner::router().route_layer(middleware::from_fn(admin)))
        .route_layer(middleware::from_fn_with_state(
            pool.clone(),
            hamster_auth::require_user,
        ));
    let api = hamster_auth::router()
        .merge(protected)
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::map_response(
            |mut response: Response| async move {
                response.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("no-store"),
                );
                response
            },
        ));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(assets))
        .with_state(pool)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let addr: SocketAddr = env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:3334".into())
        .parse()?;
    let assets = env::var_os("WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "web/dist".into());
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|conn, _| {
            Box::pin(async move {
                sqlx::query("SET default_transaction_read_only = on")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        })
        .connect(&env::var("DATABASE_URL")?)
        .await?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Hamster preview listening on {}", listener.local_addr()?);
    axum::serve(listener, app(pool, assets))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
