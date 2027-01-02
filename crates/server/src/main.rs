mod bootstrap;
mod calendar;
mod library;
mod personal;
mod reports;
mod review;
mod storage;
mod title_settings;
mod upgrade;
mod watched;
use axum::{
    Extension, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::get,
};
use hamster_auth::User;
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{env, net::SocketAddr, path::PathBuf};
use tower_http::services::{ServeDir, ServeFile};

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

fn enabled(key: &str) -> bool {
    matches!(env::var(key).as_deref(), Ok("1" | "true"))
}

async fn policy(
    State(writable): State<bool>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if !req.method().is_safe() {
        let path = req.uri().path();
        if req.headers().contains_key(header::COOKIE)
            && !req.headers().get("x-hamster").is_some_and(|v| v == "1")
        {
            return Err(StatusCode::FORBIDDEN);
        }
        let ephemeral = (req.method() == axum::http::Method::POST && path == "/playback/hls")
            || (req.method() == axum::http::Method::DELETE
                && path
                    .strip_prefix("/playback/hls/")
                    .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()));
        let preview = ephemeral
            || matches!(path, "/customformats/test" | "/watch-providers/batch")
            || matches!(
                path.split('/').collect::<Vec<_>>().as_slice(),
                ["", "qualityprofiles", _, "test"]
            );
        if !writable && !preview && !matches!(path, "/login" | "/logout" | "/scan-preview") {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    Ok(next.run(req).await)
}

fn app(
    pool: PgPool,
    assets: PathBuf,
    writable: bool,
    jobs: bool,
    sessions: hamster_auth::Sessions,
) -> Router {
    let protected = hamster_movies::router()
        .merge(hamster_tv::router())
        .merge(hamster_recommendations::router())
        .merge(hamster_tags::router())
        .merge(hamster_watchlist::router())
        .merge(hamster_notices::router())
        .merge(calendar::router())
        .merge(personal::router())
        .merge(watched::router())
        .merge(reports::router())
        .route(
            "/dashboard",
            get(
                |State(pool): State<PgPool>, Extension(user): Extension<User>| async move {
                    let mut data =
                        sqlx::query_scalar::<_, serde_json::Value>(include_str!("dashboard.sql"))
                            .fetch_one(&pool)
                            .await
                            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
                    // Stalled imports are release names from everyone's queue.
                    if !user.is_admin {
                        data["stuck"] = serde_json::json!([]);
                    }
                    Ok::<_, StatusCode>(axum::Json(data))
                },
            ),
        )
        .merge(hamster_account::router())
        .merge(hamster_auth::protected())
        .merge(hamster_playback::router())
        .merge(hamster_artwork::router())
        .merge(hamster_editions::router())
        .merge(hamster_jobs::router())
        .merge(hamster_discovery::search_router())
        .merge(
            hamster_admin::router()
                .merge(hamster_imports::router())
                .merge(hamster_formats::router())
                .merge(hamster_integrations::router())
                .merge(hamster_system::router())
                .merge(hamster_discovery::router())
                .merge(hamster_editions::admin_router())
                .merge(hamster_search::router())
                .merge(library::router())
                .merge(title_settings::router())
                .merge(review::router())
                .merge(reports::admin_router())
                .merge(hamster_notices::admin_router())
                .merge(storage::router())
                .merge(hamster_versions::router())
                .merge(hamster_tv::admin_router())
                .merge(hamster_lists::router())
                .merge(hamster_naming::router())
                .merge(hamster_connections::router())
                .route_layer(middleware::from_fn(admin)),
        )
        .route(
            "/capabilities",
            get(move |State(pool): State<PgPool>| async move {
                let media = hamster_admin::enabled_media(&pool).await?;
                Ok::<_, StatusCode>(axum::Json(
                    serde_json::json!({"writable":writable,"jobs":jobs,"media":media}),
                ))
            }),
        )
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
        .layer(Extension(sessions))
        .layer(DefaultBodyLimit::max(256 * 1024))
        .layer(middleware::from_fn_with_state(writable, policy))
        .layer(middleware::map_response(
            |mut response: Response| async move {
                // Relayed covers, cached artwork and book pages set their own lifetime.
                let cover = response
                    .headers()
                    .get(header::CACHE_CONTROL)
                    .is_some_and(|v| {
                        v == "private, max-age=2592000"
                            || v == hamster_artwork::STORED
                            || v == hamster_artwork::FALLBACK
                            || v == hamster_playback::pages::CACHED
                    });
                if !cover {
                    response.headers_mut().insert(
                        header::CACHE_CONTROL,
                        header::HeaderValue::from_static("no-store"),
                    );
                }
                response
            },
        ));
    let mut web = Router::new();
    for path in [
        "/dashboard",
        "/library",
        "/library/add",
        "/requests",
        "/watchlist",
        "/activity",
        "/activity/history",
        "/activity/imports",
        "/activity/queue",
        "/search",
        "/discover/{kind}/{lane}",
        "/discover/{kind}",
        "/discover",
        "/explore",
        "/explore/{kind}",
        "/explore/{kind}/{lane}",
        "/settings/{area}",
        "/calendar",
        "/settings",
        "/movie/{id}",
        "/tvshow/{id}",
        "/artist/{id}",
        "/album/{id}",
        "/author/{id}",
        "/book/{id}",
    ] {
        web = web.route_service(path, ServeFile::new(assets.join("index.html")));
    }
    web.route("/health", get(hamster_system::health))
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(assets))
        .with_state(pool)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(serve());
    // A call stuck on a stalled share would otherwise hold back the exit
    // forever. Docker kills the process after ten seconds.
    runtime.shutdown_timeout(std::time::Duration::from_secs(8));
    result
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let addr: SocketAddr = env::var("BIND_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:3334".into())
        .parse()?;
    let assets = env::var_os("WEB_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| "web/dist".into());
    let args: Vec<_> = env::args().skip(1).collect();
    if let [option, email] = args.as_slice()
        && matches!(option.as_str(), "--init" | "--reset-password")
    {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect(&hamster_system::database_url()?)
            .await?;
        if option == "--reset-password" {
            if !enabled("HAMSTER_WRITABLE") {
                return Err("--reset-password requires HAMSTER_WRITABLE=true".into());
            }
            upgrade::check(&pool, false).await?;
            return bootstrap::reset_password(&pool, email.trim()).await;
        }
        return bootstrap::init(&pool, email.trim()).await;
    }
    let check_only = args == ["--check"];
    let migrate_only = args == ["--migrate"];
    if !args.is_empty() && !check_only && !migrate_only {
        return Err(
            "Usage: hamster-server [--init EMAIL | --reset-password EMAIL | --check | --migrate]"
                .into(),
        );
    }
    let writable = !check_only && enabled("HAMSTER_WRITABLE");
    let jobs = writable && enabled("HAMSTER_JOBS");
    let options = PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_secs(5))
        .max_connections(8)
        .after_connect(move |conn, _| {
            Box::pin(async move {
                if writable {
                    return Ok(());
                }
                sqlx::query("SET default_transaction_read_only = on")
                    .execute(conn)
                    .await?;
                Ok(())
            })
        });
    let url = hamster_system::database_url()?;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(55);
    let pool = loop {
        match options.clone().connect(&url).await {
            Ok(pool) => break pool,
            Err(sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut)
                if tokio::time::Instant::now() < deadline =>
            {
                eprintln!("Waiting for PostgreSQL");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(err) => return Err(err.into()),
        }
    };
    if migrate_only && !writable {
        return Err("--migrate requires HAMSTER_WRITABLE=true".into());
    }
    upgrade::check(
        &pool,
        writable && (migrate_only || enabled("HAMSTER_MIGRATE")),
    )
    .await?;
    if check_only || migrate_only {
        println!("Hamster schema compatible");
        return Ok(());
    }
    let sessions = if writable {
        let mut conn = pool.acquire().await?;
        if !upgrade::has_sessions(&mut conn).await? {
            return Err(
                "Missing session table. Back up and run --migrate with HAMSTER_WRITABLE=true."
                    .into(),
            );
        }
        if !watched::has_table(&mut conn).await? {
            return Err(
                "Missing watched table. Back up and run --migrate with HAMSTER_WRITABLE=true."
                    .into(),
            );
        }
        if !reports::has_table(&mut conn).await? {
            return Err(
                "Missing problem reports table. Back up and run --migrate with HAMSTER_WRITABLE=true."
                    .into(),
            );
        }
        let missing = hamster_notices::missing(&mut conn).await?;
        if !missing.is_empty() {
            return Err(format!(
                "Missing request notice tables or columns: {}. Back up and run --migrate with HAMSTER_WRITABLE=true.",
                missing.join(", ")
            )
            .into());
        }
        hamster_auth::Sessions::Database
    } else {
        hamster_auth::Sessions::Preview
    };
    let listener = tokio::net::TcpListener::bind(addr).await?;
    if jobs {
        tokio::spawn(hamster_search::run_automation(pool.clone()));
        tokio::spawn(hamster_tv::follow(pool.clone()));
        tokio::spawn(hamster_editions::run(pool.clone()));
        tokio::spawn(hamster_jobs::run(pool.clone()));
        tokio::spawn(hamster_notices::run(pool.clone()));
        if enabled("HAMSTER_AUTO_IMPORT") {
            tokio::spawn(hamster_imports::run(pool.clone()));
        }
    }
    tracing::info!(
        writable,
        jobs,
        "Hamster listening on {}",
        listener.local_addr()?
    );
    axum::serve(
        listener,
        app(pool, assets, writable, jobs, sessions)
            .into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let mut term = signal(SignalKind::terminate()).expect("SIGTERM handler");
            tokio::select! {
                _ = tokio::signal::ctrl_c() => (),
                _ = term.recv() => (),
            }
        }
        #[cfg(not(unix))]
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}
