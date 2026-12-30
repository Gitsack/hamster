//! What Best match and Automatic choose from a mock indexer. Automatic hands its choice to a
//! mock client. Every title and release is made up.
use super::*;
use std::sync::Arc;

type Offer<'a> = (&'a str, i64);
#[derive(Default)]
struct Mock {
    feed: String,
    sent: usize,
}
pub(crate) struct Library {
    pub pool: PgPool,
    user: User,
    mock: Arc<Mutex<Mock>>,
    server: tokio::task::JoinHandle<()>,
    _serial: Box<dyn Send>,
}
impl Drop for Library {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Library {
    /// One wanted film, "North Harbor" (2026), and a profile that lists Bluray 2160p and
    /// 1080p, Web 2160p and 1080p, then HDTV 1080p.
    pub async fn new() -> Self {
        let (pool, serial) = temporary_library().await.unwrap();
        let mock = Arc::new(Mutex::new(Mock::default()));
        let (feed, client) = (mock.clone(), mock.clone());
        let app = Router::new()
            .route(
                "/api",
                get(move || async move { feed.lock().unwrap().feed.clone() }).post(
                    move || async move {
                        let mut mock = client.lock().unwrap();
                        mock.sent += 1;
                        Json(json!({"status":true,"nzo_ids":[format!("job-{}", mock.sent)]}))
                    },
                ),
            )
            .route("/file", get(|| async { "<nzb/>" }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let user = User {
            id: Uuid::new_v4(),
            email: String::new(),
            full_name: None,
            is_admin: true,
        };
        // The key must not occur in a title: results that contain it are dropped.
        for (sql, settings) in [
            (
                "INSERT INTO indexers(name,type,settings,created_at) VALUES('Mock','newznab',$1,now())",
                json!({"baseUrl":format!("http://{addr}"),"apiKey":"mockonly"}),
            ),
            (
                "INSERT INTO download_clients(name,type,settings,created_at) VALUES('Mock','sabnzbd',$1,now())",
                json!({"host":"127.0.0.1","port":addr.port(),"apiKey":"mockonly"}),
            ),
            (
                "INSERT INTO quality_profiles(name,media_type,cutoff,items,requirements,max_size_mb,created_at) VALUES('Good','movies',1,$1,'{\"minCustomFormatScore\":0}',25000,now())",
                [1, 2, 4, 5, 7]
                    .iter()
                    .map(|id| json!({"id":id,"allowed":true}))
                    .collect(),
            ),
        ] {
            sqlx::query(sql)
                .bind(settings)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO users(id,email,password,is_admin,created_at) VALUES($1,'admin@test','none',true,now())")
            .bind(user.id).execute(&pool).await.unwrap();
        sqlx::raw_sql("INSERT INTO movies(title,year,quality_profile_id,requested,created_at) SELECT 'North Harbor',2026,id,true,now() FROM quality_profiles")
            .execute(&pool).await.unwrap();
        let rules = LIBRARIES
            .iter()
            .map(|(key, _)| {
                let mode = if *key == "movies" {
                    Mode::Automatic
                } else {
                    Mode::Manual
                };
                let rule = Rule {
                    mode,
                    upgrades: false,
                };
                (key.to_string(), rule)
            })
            .collect();
        let change = Change {
            revision: Uuid::nil(),
            rules,
            confirm_automatic: true,
        };
        let saved = configure(State(pool.clone()), Extension(user.clone()), Json(change)).await;
        assert!(saved.is_ok(), "automation is on");
        Self {
            pool,
            user,
            mock,
            server,
            _serial: Box::new(serial),
        }
    }
    pub async fn sql(&self, sql: &str) {
        sqlx::raw_sql(sql).execute(&self.pool).await.unwrap();
    }
    fn offer(&self, offers: &[Offer<'_>]) {
        let rows: String = offers.iter().map(|(title, size)| format!(
            r#"<item><title>{title}</title><enclosure length="{size}" type="application/x-nzb" url="/file"/></item>"#)).collect();
        *self.mock.lock().unwrap() = Mock {
            feed: format!("<rss><channel>{rows}</channel></rss>"),
            sent: 0,
        };
    }
    /// The Best match preview. Nothing is sent.
    pub async fn best(&self, offers: &[Offer<'_>]) -> Value {
        self.offer(offers);
        let id = sqlx::query_scalar("SELECT id FROM movies")
            .fetch_one(&self.pool)
            .await
            .unwrap();
        let route = Route {
            id,
            episode: None,
            number: None,
            requested: false,
        };
        let request = serde_json::from_value(json!({})).unwrap();
        let Ok((_, Json(found))) = run(
            self.pool.clone(),
            self.user.clone(),
            Section::Movies,
            route,
            request,
            false,
        )
        .await
        else {
            panic!("no preview")
        };
        assert_eq!(self.mock.lock().unwrap().sent, 0);
        found["release"].clone()
    }
    /// One pass of the scheduler, up to the mock client.
    pub async fn automatic(&self, offers: &[Offer<'_>]) -> Option<String> {
        self.offer(offers);
        assert!(inspect(&self.pool, Trigger::Schedule, None).await.is_ok());
        let sent: Option<String> = sqlx::query_scalar("SELECT title FROM downloads")
            .fetch_optional(&self.pool)
            .await
            .unwrap();
        assert_eq!(self.mock.lock().unwrap().sent, usize::from(sent.is_some()));
        self.sql("DELETE FROM downloads; DELETE FROM history; DELETE FROM app_settings WHERE key LIKE 'searchAttempt:%'").await;
        sent
    }
    /// Both ways must agree on `want`, a position in `offers`.
    pub async fn expect(&self, offers: &[Offer<'_>], want: Option<usize>) {
        let want = want.map(|i| offers[i].0);
        let best = self.best(offers).await;
        assert_eq!(best["title"].as_str(), want, "Best match of {offers:?}");
        let sent = self.automatic(offers).await;
        assert_eq!(sent.as_deref(), want, "Automatic from {offers:?}");
    }
}
