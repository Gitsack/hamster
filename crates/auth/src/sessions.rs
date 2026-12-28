use super::*;

// Read-only previews must neither write to the library nor accept production sessions.
#[derive(Clone, Copy)]
pub enum Sessions {
    Database,
    Preview,
}

const LIMIT: usize = 4096;

impl Sessions {
    pub(super) async fn create(
        self,
        pool: &PgPool,
        id: Uuid,
        phc: &str,
    ) -> Result<String, StatusCode> {
        let token = random_token()?;
        let key: Key = Sha256::digest(&token).into();
        let fingerprint: Key = Sha256::digest(phc).into();
        if matches!(self, Self::Preview) {
            let now = Instant::now();
            let mut sessions = PREVIEW.lock().expect("session lock");
            sessions.retain(|_, s| now < s.expires);
            if sessions.len() >= LIMIT {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            sessions.insert(
                key,
                Session {
                    user_id: id,
                    password_fingerprint: fingerprint,
                    expires: now + TTL,
                },
            );
        } else {
            let mut tx = pool.begin().await.map_err(unavailable)?;
            // Serialize cleanup and the capacity check across concurrent logins.
            sqlx::query("SELECT pg_advisory_xact_lock(379432130)")
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            sqlx::query("DELETE FROM hamster_sessions WHERE expires_at <= now()")
                .execute(&mut *tx)
                .await
                .map_err(unavailable)?;
            let inserted = sqlx::query(
                "INSERT INTO hamster_sessions(token_hash,user_id,password_fingerprint,expires_at)
                SELECT $1,$2,$3,now()+make_interval(secs => $4)
                WHERE (SELECT count(*) FROM hamster_sessions) < $5",
            )
            .bind(key.as_slice())
            .bind(id)
            .bind(fingerprint.as_slice())
            .bind(TTL.as_secs_f64())
            .bind(LIMIT as i64)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            if inserted.rows_affected() != 1 {
                return Err(StatusCode::SERVICE_UNAVAILABLE);
            }
            tx.commit().await.map_err(unavailable)?;
        }
        Ok(token)
    }

    pub(super) async fn revoke(self, pool: &PgPool, key: Key) -> Result<(), StatusCode> {
        match self {
            Self::Preview => {
                PREVIEW.lock().expect("session lock").remove(&key);
            }
            Self::Database => {
                sqlx::query("DELETE FROM hamster_sessions WHERE token_hash=$1")
                    .bind(key.as_slice())
                    .execute(pool)
                    .await
                    .map_err(unavailable)?;
            }
        }
        Ok(())
    }

    pub(super) async fn authenticate(self, pool: &PgPool, key: Key) -> Result<User, StatusCode> {
        // Read privileges and the current password on every request.
        type Account = (
            Uuid,
            Option<String>,
            String,
            bool,
            String,
            Vec<u8>,
            Option<Uuid>,
        );
        let row: Option<Account> = match self {
            Self::Preview => {
                let (id, fingerprint) = preview(key)?;
                sqlx::query_as::<_, (Option<String>, String, bool, String)>(
                    "SELECT full_name, email, is_admin, password FROM users WHERE id=$1",
                )
                .bind(id)
                .fetch_optional(pool)
                .await
                .map_err(unavailable)?
                .map(|(name, email, admin, phc)| {
                    (id, name, email, admin, phc, fingerprint.to_vec(), None)
                })
            }
            Self::Database => sqlx::query_as(
                "SELECT u.id, u.full_name, u.email, u.is_admin, u.password,
                            s.password_fingerprint, s.household_revision
                     FROM hamster_sessions s JOIN users u ON u.id=s.user_id
                     WHERE s.token_hash=$1 AND s.expires_at>now()",
            )
            .bind(key.as_slice())
            .fetch_optional(pool)
            .await
            .map_err(unavailable)?,
        };
        let (id, full_name, email, is_admin, phc, fingerprint, household) =
            row.ok_or(StatusCode::UNAUTHORIZED)?;
        if fingerprint.as_slice() != Key::from(Sha256::digest(phc))
            || (household.is_some()
                && (is_admin || household::revision(pool, id).await? != household))
        {
            return Err(StatusCode::UNAUTHORIZED);
        }
        Ok(User {
            id,
            full_name,
            email,
            is_admin,
        })
    }
}

struct Session {
    user_id: Uuid,
    password_fingerprint: Key,
    expires: Instant,
}
static PREVIEW: LazyLock<Mutex<HashMap<Key, Session>>> = LazyLock::new(Mutex::default);

fn preview(key: Key) -> Result<(Uuid, Key), StatusCode> {
    let mut sessions = PREVIEW.lock().expect("session lock");
    let session = sessions.get(&key).ok_or(StatusCode::UNAUTHORIZED)?;
    if Instant::now() >= session.expires {
        sessions.remove(&key);
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok((session.user_id, session.password_fingerprint))
}
