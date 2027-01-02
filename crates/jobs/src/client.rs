//! Download-client protocol adapters. Keep credentials and remote error bodies out of logs.
use crate::reason;
use reqwest::{Client, Response, Url, redirect::Policy};
use serde_json::{Value, json};
use std::time::Duration;

/// Deliberately opaque. Client errors and URLs can contain credentials.
#[derive(Debug)]
pub struct RemoteError;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Pause,
    Resume,
    Cancel,
}
pub(crate) struct Update {
    pub id: String,
    pub status: &'static str,
    pub progress: f64,
    pub remaining: Option<i64>,
    pub eta: Option<i32>,
    pub output: Option<String>,
    /// Why it failed, or what the client says about a transfer that is not moving.
    pub reason: Option<String>,
    /// The release name, where a client gives a retried job a new ID.
    pub name: Option<String>,
    /// Stopped for good unless someone resumes it.
    pub held: bool,
    /// The client is fetching data right now. False while it is queued, paused,
    /// checking or post-processing, so waiting there never counts as a stall.
    pub moving: bool,
}
/// Where a job stands according to a fresh listing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    Missing,
    /// Paused, with nothing left that could complete it.
    Held,
    Finished,
    Failed,
    Running,
}
pub struct Remote {
    pub http: Client,
    pub base: String,
    pub cookie: String,
    kind: String,
    settings: Value,
}
fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}
async fn decoded(response: Response) -> Result<Value, RemoteError> {
    let mut response = response.error_for_status().map_err(|_| RemoteError)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| RemoteError)? {
        if bytes.len() + chunk.len() > 16 * 1024 * 1024 {
            return Err(RemoteError);
        }
        bytes.extend(chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| RemoteError)
}
/// Multi-item selectors (e.g. "all" or comma-separated IDs) must never be accepted.
fn single(id: &str) -> Result<(), RemoteError> {
    if id.is_empty()
        || ["all", "failed", "completed"]
            .iter()
            .any(|word| id.eq_ignore_ascii_case(word))
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return Err(RemoteError);
    }
    Ok(())
}
impl Remote {
    pub fn new(kind: &str, settings: &Value) -> Result<Self, RemoteError> {
        let default_port = match kind {
            "nzbget" => 6789,
            "transmission" => 9091,
            "deluge" => 8112,
            "sabnzbd" | "qbittorrent" => 8080,
            _ => return Err(RemoteError),
        };
        let mut url = Url::parse(if settings["useSsl"] == true {
            "https://localhost"
        } else {
            "http://localhost"
        })
        .map_err(|_| RemoteError)?;
        let host = string(settings, "host").trim();
        if !host.is_empty() {
            url.set_host(Some(host)).map_err(|_| RemoteError)?
        }
        let port = settings["port"].as_u64().unwrap_or(default_port);
        url.set_port(Some(port.try_into().map_err(|_| RemoteError)?))
            .map_err(|_| RemoteError)?;
        let http = Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| RemoteError)?;
        Ok(Self {
            http,
            base: hamster_integrations::service_url(url)
                .as_str()
                .trim_end_matches('/')
                .into(),
            kind: kind.into(),
            settings: settings.clone(),
            cookie: String::new(),
        })
    }
    pub async fn login(&mut self) -> Result<(), RemoteError> {
        let password = string(&self.settings, "password");
        let (response, deluge) = match self.kind.as_str() {
            "qbittorrent" => {
                let name = self.settings["username"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .unwrap_or("admin");
                (
                    self.http
                        .post(format!("{}/api/v2/auth/login", self.base))
                        .form(&[("username", name), ("password", password)]),
                    false,
                )
            }
            "deluge" => (
                self.http
                    .post(format!("{}/json", self.base))
                    .json(&json!({"id":1,"method":"auth.login","params":[password]})),
                true,
            ),
            _ => return Ok(()),
        };
        let res = response
            .send()
            .await
            .map_err(|_| RemoteError)?
            .error_for_status()
            .map_err(|_| RemoteError)?;
        self.cookie = res
            .headers()
            .get("set-cookie")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .ok_or(RemoteError)?
            .into();
        if deluge && decoded(res).await?["result"] != true {
            return Err(RemoteError);
        }
        Ok(())
    }
    pub async fn rpc(&self, method: &str, params: Value) -> Result<Value, RemoteError> {
        let transmission = self.kind == "transmission";
        let path = match self.kind.as_str() {
            "transmission" => format!(
                "/{}/rpc",
                self.settings["urlBase"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .unwrap_or("transmission")
                    .trim_matches('/')
            ),
            "deluge" => "/json".into(),
            "nzbget" => "/jsonrpc".into(),
            _ => return Err(RemoteError),
        };
        let body = if transmission {
            json!({"method":method,"arguments":params})
        } else {
            json!({"id":2,"method":method,"params":params})
        };
        let mut req = self.http.post(format!("{}{path}", self.base)).json(&body);
        if self.kind == "deluge" {
            req = req.header("Cookie", &self.cookie)
        } else if let Some(user) = self.settings["username"].as_str() {
            req = req.basic_auth(user, self.settings["password"].as_str())
        }
        let mut res = req
            .try_clone()
            .ok_or(RemoteError)?
            .send()
            .await
            .map_err(|_| RemoteError)?;
        if transmission && res.status() == 409 {
            let session = res
                .headers()
                .get("x-transmission-session-id")
                .ok_or(RemoteError)?
                .clone();
            res = req
                .header("X-Transmission-Session-Id", session)
                .send()
                .await
                .map_err(|_| RemoteError)?;
        }
        let mut value = decoded(res).await?;
        if transmission {
            if value["result"] != "success" {
                return Err(RemoteError);
            }
            return Ok(value["arguments"].take());
        }
        if !value["error"].is_null() || value.get("result").is_none() {
            return Err(RemoteError);
        }
        Ok(value["result"].take())
    }
    async fn sab(&self, query: &[(&str, &str)]) -> Result<Value, RemoteError> {
        let res = self
            .http
            .get(format!("{}/api", self.base))
            .query(&[
                ("apikey", string(&self.settings, "apiKey")),
                ("output", "json"),
            ])
            .query(query)
            .send()
            .await
            .map_err(|_| RemoteError)?;
        decoded(res).await
    }
    pub(crate) async fn change(&self, id: &str, action: Action) -> Result<(), RemoteError> {
        single(id)?;
        match self.kind.as_str() {
            "sabnzbd" => {
                let name = match action {
                    Action::Pause => "pause",
                    Action::Resume => "resume",
                    Action::Cancel => "delete",
                };
                let result = self
                    .sab(&[
                        ("mode", "queue"),
                        ("name", name),
                        ("value", id),
                        ("del_files", "0"),
                    ])
                    .await?;
                if result["status"] != true {
                    return Err(RemoteError);
                }
            }
            "nzbget" => {
                let command = match action {
                    Action::Pause => "GroupPause",
                    Action::Resume => "GroupResume",
                    Action::Cancel => return Err(RemoteError),
                };
                let id = id.parse::<u64>().map_err(|_| RemoteError)?;
                if self.rpc("editqueue", json!([command, "", [id]])).await? != true {
                    return Err(RemoteError);
                }
            }
            "transmission" => {
                let command = match action {
                    Action::Pause => "torrent-stop",
                    Action::Resume => "torrent-start",
                    Action::Cancel => "torrent-remove",
                };
                self.rpc(command, json!({"ids":[id],"delete-local-data":false}))
                    .await?;
            }
            "deluge" => {
                let (command, params) = match action {
                    Action::Pause => ("core.pause_torrent", json!([[id]])),
                    Action::Resume => ("core.resume_torrent", json!([[id]])),
                    Action::Cancel => ("core.remove_torrent", json!([id, false])),
                };
                if self.rpc(command, params).await? == false {
                    return Err(RemoteError);
                }
            }
            "qbittorrent" => {
                let (command, legacy) = match action {
                    Action::Pause => ("stop", "pause"),
                    Action::Resume => ("start", "resume"),
                    Action::Cancel => ("delete", "delete"),
                };
                for op in [command, legacy] {
                    let res = self
                        .http
                        .post(format!("{}/api/v2/torrents/{op}", self.base))
                        .header("Cookie", &self.cookie)
                        .form(&[("hashes", id), ("deleteFiles", "false")])
                        .send()
                        .await
                        .map_err(|_| RemoteError)?;
                    if res.status().is_success() {
                        return Ok(());
                    }
                    if res.status() != 404 || command == legacy {
                        break;
                    }
                }
                return Err(RemoteError);
            }
            _ => return Err(RemoteError),
        }
        Ok(())
    }
    /// NZBGet deletes the files along with a job, so its jobs are only paused.
    pub(crate) fn keeps_jobs(&self) -> bool {
        self.kind == "nzbget"
    }
    /// `again` asks before sending the release once more, so a finished copy counts even
    /// while the failed job is still listed.
    pub(crate) async fn place(
        &self,
        id: &str,
        title: &str,
        again: bool,
    ) -> Result<Place, RemoteError> {
        let updates = self.updates().await?;
        let ended = |u: &Update| matches!(u.status, "failed" | "importing");
        let job = updates.iter().find(|u| u.id == id);
        // A retry in SABnzbd replaces the failed job, so a finished copy counts as well.
        let copy = updates.iter().any(|u| {
            u.id != id
                && (!ended(u) || (again || job.is_none()) && u.status == "importing")
                && u.name.as_deref().is_some_and(|n| same_release(title, n))
        });
        Ok(match job {
            _ if copy => Place::Running,
            None => Place::Missing,
            Some(u) if u.status == "failed" => Place::Failed,
            Some(u) if ended(u) => Place::Finished,
            Some(u) if u.held => Place::Held,
            Some(_) => Place::Running,
        })
    }
    /// Asks the client to drop a job and keep its files. The answer proves nothing: SABnzbd
    /// confirms history deletions of running jobs, and qBittorrent those of unknown ones.
    /// Check `place` afterwards.
    pub(crate) async fn discard(&self, id: &str, finished: bool) -> Result<(), RemoteError> {
        match (self.kind.as_str(), finished) {
            ("nzbget", true) => Ok(()),
            ("nzbget", false) => self.change(id, Action::Pause).await,
            ("sabnzbd", true) => {
                single(id)?;
                let result = self
                    .sab(&[
                        ("mode", "history"),
                        ("name", "delete"),
                        ("value", id),
                        ("del_files", "0"),
                    ])
                    .await?;
                if result["status"] != true {
                    return Err(RemoteError);
                }
                Ok(())
            }
            _ => self.change(id, Action::Cancel).await,
        }
    }
    /// Only torrents can fail while they are paused. A usenet job must have run again.
    pub(crate) fn torrents(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "transmission" | "deluge" | "qbittorrent"
        )
    }
    /// Whether a person stopped this torrent, even if it has failed since. Its state only says
    /// "error", but qBittorrent's filter still knows. Deluge ignores a pause after an error and
    /// Transmission stops a failed torrent itself, so for them this is None.
    pub(crate) async fn stopped(&self, id: &str) -> Result<Option<bool>, RemoteError> {
        if self.kind != "qbittorrent" {
            return Ok(None);
        }
        single(id)?;
        let get = async |path: &str| {
            let url = format!("{}/api/v2/{path}", self.base);
            let request = self.http.get(url).header("Cookie", &self.cookie);
            let response = request.send().await.map_err(|_| RemoteError)?;
            response.error_for_status().map_err(|_| RemoteError)
        };
        // An unknown filter lists everything, so ask for the right name.
        let version = get("app/webapiVersion").await?.text().await;
        let version = version.map_err(|_| RemoteError)?;
        let mut parts = version.trim().split('.').map(str::parse::<u32>);
        let (Some(Ok(major)), Some(Ok(minor))) = (parts.next(), parts.next()) else {
            return Err(RemoteError);
        };
        let filter = if (major, minor) >= (2, 11) {
            "stopped"
        } else {
            "paused"
        };
        let list = decoded(get(&format!("torrents/info?filter={filter}&hashes={id}")).await?);
        let list = list.await?;
        let list = list.as_array().ok_or(RemoteError)?;
        Ok(Some(list.iter().any(|v| v["hash"] == id)))
    }
    /// qBittorrent lists a failed torrent as "error" and nothing more. Only its log has the
    /// system's message, by torrent name. Anything but one clear and recent entry for this
    /// torrent leaves the failure unexplained.
    pub(crate) async fn file_error(&self, id: &str, now: i64) -> Option<String> {
        if self.kind != "qbittorrent" {
            return None;
        }
        let get = async |path: &str| {
            let url = format!("{}/api/v2/{path}", self.base);
            let request = self.http.get(url).header("Cookie", &self.cookie);
            decoded(request.send().await.ok()?).await.ok()
        };
        let list = get("torrents/info").await?;
        let torrents = list.as_array()?;
        let job = torrents
            .iter()
            .find(|v| v["hash"] == id && v["state"] == "error")?;
        let name = job["name"].as_str().filter(|name| !name.is_empty())?;
        if torrents.iter().filter(|v| v["name"] == name).count() != 1 {
            return None;
        }
        let log = get("log/main?normal=false&info=false&warning=true&critical=false").await?;
        let since = job["added_on"].as_i64()?.max(now - 3600);
        let text = logged_file_error(log.as_array()?, name, since)?;
        reason::clean(
            &format!("qBittorrent reported a file error: {text}"),
            &self.settings,
        )
    }
    pub(crate) async fn updates(&self) -> Result<Vec<Update>, RemoteError> {
        let mut updates = vec![];
        match self.kind.as_str() {
            "sabnzbd" => {
                let q = self.sab(&[("mode", "queue"), ("limit", "1000")]).await?;
                let h = self.sab(&[("mode", "history"), ("limit", "250")]).await?;
                // SABnzbd calls every waiting job "Downloading". Only the first one has the
                // connections to itself, so only that one can stall.
                let mut first = q["queue"]["paused"] != true && q["queue"]["status"] != "Paused";
                for v in q["queue"]["slots"].as_array().ok_or(RemoteError)? {
                    let status = match string(v, "status") {
                        "Paused" => "paused",
                        "Queued" => "queued",
                        _ => "downloading",
                    };
                    let mut row = Update::new(string(v, "nzo_id"), status, num(&v["percentage"]));
                    row.remaining = mb(&v["mbleft"]);
                    row.eta = eta(string(v, "timeleft"));
                    row.moving = string(v, "status") == "Downloading" && std::mem::take(&mut first);
                    row.name = v["filename"].as_str().map(String::from);
                    updates.push(row);
                }
                for v in h["history"]["slots"].as_array().ok_or(RemoteError)? {
                    let status = match string(v, "status") {
                        "Completed" => "importing",
                        "Failed" => "failed",
                        _ => PROCESSING,
                    };
                    let mut row = Update::new(string(v, "nzo_id"), status, 100.);
                    row.output = v["storage"].as_str().map(String::from);
                    row.reason = v["fail_message"].as_str().map(String::from);
                    row.name = v["name"].as_str().map(String::from);
                    updates.push(row)
                }
            }
            "nzbget" => {
                for method in ["listgroups", "history"] {
                    let result = self
                        .rpc(
                            method,
                            if method == "history" {
                                json!([false])
                            } else {
                                json!([])
                            },
                        )
                        .await?;
                    for v in result.as_array().ok_or(RemoteError)? {
                        let Some(id) = v["NZBID"].as_u64() else {
                            continue;
                        };
                        let code = string(v, "Status");
                        let active = method == "listgroups";
                        // A paused job stays "DOWNLOADING" while its last articles hang.
                        let paused = active && code == "DOWNLOADING" && all_paused(v);
                        let status = match code.split('/').next().unwrap_or("") {
                            _ if paused => "paused",
                            "SUCCESS" => "importing",
                            "FAILURE" | "DELETED" => "failed",
                            // Finished without usable files. Nothing else would ever end it.
                            "WARNING"
                                if ["PASSWORD", "DAMAGED", "REPAIRABLE", "SPACE", "SKIPPED"]
                                    .iter()
                                    .any(|c| code.ends_with(c)) =>
                            {
                                "failed"
                            }
                            // Downloaded, but a script failed or a few articles are missing
                            // and there was nothing to repair with. The import checks the file.
                            "WARNING" => "importing",
                            "QUEUED" | "FETCHING" => "queued",
                            "PAUSED" => "paused",
                            _ if !active => PROCESSING,
                            _ => "downloading",
                        };
                        let total = num(&v["FileSizeMB"]);
                        let percent = if total > 0. {
                            100. - 100. * num(&v["RemainingFileSizeMB"]) / total
                        } else {
                            0.
                        };
                        let mut row = Update::new(&id.to_string(), status, percent);
                        row.output = v["FinalDir"]
                            .as_str()
                            .filter(|v| !v.is_empty())
                            .or_else(|| v["DestDir"].as_str())
                            .map(String::from);
                        row.remaining = mb(&v["RemainingFileSizeMB"]);
                        row.moving = status == "downloading" && code == "DOWNLOADING";
                        row.held = code == "PAUSED" || paused && beyond_reach(v);
                        row.reason = reason::nzbget(code);
                        row.name = v["NZBName"].as_str().map(String::from);
                        updates.push(row)
                    }
                }
            }
            "transmission" => {
                let result=self.rpc("torrent-get",json!({"fields":["hashString","name","status","percentDone","eta","leftUntilDone","downloadDir","error","errorString","isFinished"]})).await?;
                for v in result["torrents"].as_array().ok_or(RemoteError)? {
                    let progress = 100. * num(&v["percentDone"]);
                    let status = if v["error"] == 3 {
                        "failed"
                    } else if v["isFinished"] == true || progress >= 100. {
                        "importing"
                    } else {
                        match v["status"].as_i64() {
                            Some(0) => "paused",
                            Some(4) => "downloading",
                            _ => "queued",
                        }
                    };
                    let mut row = Update::new(string(v, "hashString"), status, progress);
                    row.eta = seconds(v);
                    row.remaining = v["leftUntilDone"].as_i64();
                    row.output = folder(v, "downloadDir");
                    row.moving = status == "downloading";
                    if v["error"].as_i64().is_some_and(|code| code != 0) {
                        row.reason = v["errorString"].as_str().map(String::from);
                    }
                    updates.push(row);
                }
            }
            "deluge" => {
                let result = self
                    .rpc(
                        "core.get_torrents_status",
                        json!([
                            {},
                            [
                                "name",
                                "state",
                                "progress",
                                "total_size",
                                "total_done",
                                "eta",
                                "save_path",
                                "is_finished",
                                "message",
                                "tracker_status"
                            ]
                        ]),
                    )
                    .await?;
                for (id, v) in result.as_object().ok_or(RemoteError)? {
                    let status = if v["is_finished"] == true {
                        "importing"
                    } else {
                        match string(v, "state") {
                            "Error" => "failed",
                            "Paused" => "paused",
                            "Seeding" => "importing",
                            "Downloading" => "downloading",
                            _ => "queued",
                        }
                    };
                    let mut row = Update::new(id, status, num(&v["progress"]));
                    row.remaining =
                        Some((num(&v["total_size"]) - num(&v["total_done"])).max(0.) as i64);
                    row.eta = seconds(v);
                    row.output = folder(v, "save_path");
                    row.moving = status == "downloading";
                    row.reason = if status == "failed" {
                        v["message"].as_str().filter(|m| *m != "OK")
                    } else {
                        v["tracker_status"].as_str().filter(|m| m.contains("Error"))
                    }
                    .map(String::from);
                    updates.push(row)
                }
            }
            "qbittorrent" => {
                let response = self
                    .http
                    .get(format!("{}/api/v2/torrents/info", self.base))
                    .header("Cookie", &self.cookie)
                    .send()
                    .await
                    .map_err(|_| RemoteError)?;
                for v in decoded(response).await?.as_array().ok_or(RemoteError)? {
                    let progress = 100. * num(&v["progress"]);
                    let state = string(v, "state");
                    let status = match state {
                        "error" | "missingFiles" => "failed",
                        "moving" | "checkingDL" | "checkingUP" | "checkingResumeData" => "queued",
                        _ if progress >= 100. => "importing",
                        "pausedDL" | "stoppedDL" => "paused",
                        "queuedDL" => "queued",
                        _ => "downloading",
                    };
                    let mut row = Update::new(string(v, "hash"), status, progress);
                    row.remaining = v["amount_left"].as_i64();
                    row.eta = seconds(v).filter(|s| *s != 8640000);
                    row.output = v["content_path"].as_str().map(String::from);
                    row.moving = matches!(
                        state,
                        "downloading" | "forcedDL" | "stalledDL" | "metaDL" | "forcedMetaDL"
                    ) && status == "downloading";
                    // The list has states but no messages.
                    row.reason = match state {
                        "missingFiles" => {
                            Some("The downloaded files are missing from the client's folder.")
                        }
                        "stalledDL" => Some("No peer is sending data."),
                        "metaDL" | "forcedMetaDL" => {
                            Some("Still waiting for the torrent details from peers.")
                        }
                        _ => None,
                    }
                    .map(String::from);
                    updates.push(row)
                }
            }
            _ => return Err(RemoteError),
        }
        for u in &mut updates {
            u.held |= u.status == "paused" && self.kind != "nzbget";
            u.output = u
                .output
                .take()
                .filter(|v| !v.is_empty())
                .map(|v| mapped(&self.settings, v));
            u.reason = u
                .reason
                .take()
                .and_then(|text| reason::clean(&text, &self.settings));
            if u.status == "failed" && u.reason.is_none() {
                u.reason = Some(reason::fallback(&self.kind));
            }
        }
        Ok(updates)
    }
}
impl Update {
    pub(crate) fn new(id: &str, status: &'static str, progress: f64) -> Self {
        Self {
            id: id.into(),
            status,
            progress: progress.clamp(0., 100.),
            remaining: None,
            eta: None,
            output: None,
            reason: None,
            name: None,
            held: false,
            moving: false,
        }
    }
}
/// In the client's hands after the transfer: verifying, unpacking or running a script.
pub(crate) const PROCESSING: &str = "processing";

/// The system's message in the newest entry about this torrent, such as "No space left on
/// device". The entry is: File error alert. Torrent: "NAME". File: "PATH". Reason: "NAME
/// OPERATION (PATH) error: MESSAGE"
fn logged_file_error(log: &[Value], name: &str, since: i64) -> Option<String> {
    let start = format!("File error alert. Torrent: \"{name}\". File: \"");
    let entry = log
        .iter()
        .rev()
        .find(|v| string(v, "message").starts_with(&start))?;
    if entry["timestamp"].as_i64()? < since {
        return None;
    }
    let (_, text) = string(entry, "message").rsplit_once(") error: ")?;
    let text = text.trim_end_matches('"').trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The same release, although the client may have cleaned or cut the name.
fn same_release(title: &str, name: &str) -> bool {
    let plain = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let (title, name) = (plain(title), plain(name));
    !name.is_empty() && (title == name || name.len() >= 60 && title.starts_with(&name))
}
/// NZBGet splits 64-bit sizes in two.
fn split(v: &Value, key: &str) -> Option<u64> {
    let part = |half| v[format!("{key}{half}")].as_u64();
    Some((part("Hi")? << 32) | part("Lo")?)
}
fn all_paused(v: &Value) -> bool {
    let left = split(v, "RemainingSize");
    left.is_some_and(|n| n > 0) && left == split(v, "PausedSize")
}
/// More articles are missing than the open connections could still deliver. Repair files
/// don't count towards completion, so with any of those left this cannot be told.
fn beyond_reach(v: &Value) -> bool {
    let n = |key: &str| v[key].as_i64();
    let open = || {
        let done = n("SuccessArticles")? + n("FailedArticles")?;
        Some(n("RemainingParCount")? == 0 && n("TotalArticles")? - done > n("ActiveDownloads")?)
    };
    open().unwrap_or(false)
}
fn num(value: &Value) -> f64 {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|n| n.is_finite())
        .unwrap_or_default()
}
fn mb(value: &Value) -> Option<i64> {
    if value.is_null() {
        None
    } else {
        Some((num(value) * 1048576.).max(0.) as i64)
    }
}
fn seconds(v: &Value) -> Option<i32> {
    v["eta"].as_u64()?.try_into().ok()
}
fn eta(raw: &str) -> Option<i32> {
    let mut parts = raw.split(':');
    let h = parts.next()?.parse::<i32>().ok()?;
    let m = parts.next()?.parse::<i32>().ok()?;
    let s = parts.next()?.parse::<i32>().ok()?;
    if h < 0 || !(0..60).contains(&m) || !(0..60).contains(&s) || parts.next().is_some() {
        return None;
    }
    h.checked_mul(3600)?.checked_add(m * 60 + s)
}
fn folder(v: &Value, key: &str) -> Option<String> {
    let path = std::path::Path::new(v[key].as_str()?);
    let name = v["name"].as_str()?;
    if !path.is_absolute()
        || name.is_empty()
        || name.contains(['/', '\\'])
        || matches!(name, "." | "..")
    {
        return None;
    }
    Some(path.join(name).to_string_lossy().into())
}
fn mapped(settings: &Value, path: String) -> String {
    let source = string(settings, "remotePath");
    let target = string(settings, "localPath");
    if !source.is_empty()
        && !target.is_empty()
        && let Ok(suffix) = std::path::Path::new(&path).strip_prefix(source)
    {
        return std::path::Path::new(target)
            .join(suffix)
            .to_string_lossy()
            .into();
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logged_file_error_belongs_to_one_torrent_and_moment() {
        let entry = |time: i64, name: &str, text: &str| {
            json!({"id":1,"type":4,"timestamp":time,"message":format!(
                "File error alert. Torrent: \"{name}\". File: \"/d/{name}/a (1).mkv\". Reason: \"{name} file_write (/d/{name}/a (1).mkv) error: {text}\"")})
        };
        let full = "No space left on device";
        let find = |log: &[Value]| logged_file_error(log, "River", 100);
        assert_eq!(find(&[entry(100, "River", full)]).as_deref(), Some(full));
        // The newest entry decides, also when it says something else.
        let log = [
            entry(100, "River", full),
            entry(101, "River", "File name too long"),
        ];
        assert_eq!(find(&log).as_deref(), Some("File name too long"));
        for log in [
            vec![],
            vec![entry(99, "River", full)],
            vec![entry(100, "River 2", full)],
            vec![json!({"timestamp":100,"message":"Torrent errored. Torrent: \"River\""})],
            // Another interface language.
            vec![
                json!({"timestamp":100,"message":format!("Dateifehler. Torrent: \"River\". Grund: \"River file_write (a) error: {full}\"")}),
            ],
            vec![json!({"message":entry(100, "River", full)["message"]})],
        ] {
            assert_eq!(find(&log), None, "{log:?}");
        }
    }
}
