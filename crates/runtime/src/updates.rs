use crate::installer::{sources::state_file, stage_json, write_json_atomically, InstallerError};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs, io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;

use crate::installer::sources::{PRO_REV, SEED_REV};

struct Repo {
    name: &'static str,
    ids: &'static [&'static str],
    branch: &'static str,
    rev: &'static str,
}
const REPOS: &[Repo] = &[
    Repo {
        name: "treehog2/kukkiri",
        ids: &["mosaic-kukkiri-kiyo-v4", "mosaic-kukkiri-kiyo-ltx-v12"],
        branch: "main",
        rev: "8de1e03af4b005162c5c0f008a30e6b18962df8f",
    },
    Repo {
        name: "numz/ComfyUI-SeedVR2_VideoUpscaler",
        ids: &["upscale-seedvr2-3b", "upscale-seedvr2-7b"],
        branch: "HEAD",
        rev: SEED_REV,
    },
    Repo {
        name: "Zarxrax/ProPainterX",
        ids: &["watermark-propainterx"],
        branch: "HEAD",
        rev: PRO_REV,
    },
    Repo {
        name: "OpenImagingLab/FlashVSR_Plus",
        ids: &["upscale-flashvsr-plus"],
        branch: "main",
        rev: "b515ffc6dba57fdc9ad84c66cadd87d05f27590a",
    },
];
pub(crate) fn pinned(id: &str) -> Option<&'static str> {
    REPOS
        .iter()
        .find(|repo| repo.ids.contains(&id))
        .map(|repo| repo.rev)
}

#[derive(Default)]
pub struct UpdatePrivacy(std::sync::Mutex<CancellationToken>);

impl UpdatePrivacy {
    pub fn set_private(&self, private: bool) {
        let mut token = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if private {
            token.cancel();
        } else if token.is_cancelled() {
            // Leaving private mode must never re-enable an earlier in-flight check.
            *token = CancellationToken::new();
        }
    }

    fn persist_automatic(
        &self,
        cancel: &CancellationToken,
        path: &Path,
        staging: tempfile::NamedTempFile,
    ) -> Result<(), InstallerError> {
        // Keep the final rename ordered with set_private, including a private-on/off cycle.
        let current = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if current.is_cancelled() || cancel.is_cancelled() {
            drop(current);
            return Ok(());
        }
        staging.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    fn token(&self, private: bool, manual: bool) -> CancellationToken {
        if manual {
            return CancellationToken::new();
        }
        let token = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .child_token();
        if private {
            token.cancel()
        }
        token
    }
}

static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
const TTL: u64 = 86400;
const CACHE: &str = "update-cache.json";

fn enabled() -> bool {
    true
}
#[derive(Serialize, Deserialize)]
struct Cache {
    #[serde(default = "enabled")]
    auto_check_updates: bool,
    #[serde(default)]
    repos: BTreeMap<String, Entry>,
    #[serde(default)]
    dismissed: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Entry {
    etag: Option<String>,
    checked_at_unix_secs: u64,
    latest_rev: String,
    latest_label: String,
    release_url: String,
    summary: String,
    failed: bool,
}

#[derive(Serialize)]
pub struct Report {
    pub auto_check_updates: bool,
    pub engines: BTreeMap<String, Update>,
}
#[derive(Serialize)]
pub struct Update {
    status: &'static str,
    pinned_rev: &'static str,
    latest_rev: String,
    latest_label: String,
    summary: String,
    release_url: String,
}

fn valid_rev(rev: &str) -> bool {
    rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit())
}
fn changes(repo: &Repo, latest: &str) -> String {
    format!(
        "https://github.com/{}/compare/{}...{}",
        repo.name, repo.rev, latest
    )
}
fn offline() -> bool {
    std::env::var("HINOMO_OFFLINE").as_deref() == Ok("1")
}
impl Cache {
    fn load(data: &Path) -> Result<Self, InstallerError> {
        match fs::read(state_file(data, CACHE)?) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self {
                auto_check_updates: true,
                repos: BTreeMap::new(),
                dismissed: BTreeMap::new(),
            }),
            Err(e) => Err(e.into()),
        }
    }
    fn destination(data: &Path) -> Result<std::path::PathBuf, InstallerError> {
        let file = state_file(data, CACHE)?;
        fs::create_dir_all(file.parent().unwrap())?;
        Ok(file)
    }
    fn save(&self, data: &Path) -> Result<(), InstallerError> {
        write_json_atomically(&Self::destination(data)?, self)
    }
    fn save_automatic(
        &self,
        data: &Path,
        privacy: &UpdatePrivacy,
        cancel: &CancellationToken,
        #[cfg(test)] before_persist: impl FnOnce(),
    ) -> Result<(), InstallerError> {
        let path = Self::destination(data)?;
        let staging = stage_json(&path, self)?;
        #[cfg(test)]
        before_persist();
        privacy.persist_automatic(cancel, &path, staging)
    }
    fn report(&self, offline: bool) -> Report {
        let mut engines = BTreeMap::new();
        for repo in REPOS {
            let empty = Entry::default();
            let entry = self.repos.get(repo.name).unwrap_or(&empty);
            for &id in repo.ids {
                let status = if offline || entry.failed || !valid_rev(&entry.latest_rev) {
                    "unavailable"
                } else if entry.latest_rev == repo.rev {
                    "up_to_date"
                } else if self.dismissed.get(id) == Some(&entry.latest_rev) {
                    "dismissed"
                } else {
                    "update_available_unverified"
                };
                engines.insert(
                    id.into(),
                    Update {
                        status,
                        pinned_rev: repo.rev,
                        latest_rev: entry.latest_rev.clone(),
                        latest_label: entry.latest_label.clone(),
                        summary: entry.summary.clone(),
                        release_url: changes(repo, &entry.latest_rev),
                    },
                );
            }
        }
        Report {
            auto_check_updates: self.auto_check_updates,
            engines,
        }
    }
    async fn refresh(
        &mut self,
        provider: &impl Provider,
        now: u64,
        cancel: &CancellationToken,
        manual: bool,
        offline: bool,
    ) -> bool {
        if offline || cancel.is_cancelled() || (!manual && !self.auto_check_updates) {
            return false;
        }
        let mut changed = false;
        for repo in REPOS {
            let entry = self.repos.entry(repo.name.into()).or_default();
            if !manual
                && entry.checked_at_unix_secs > 0
                && now
                    .checked_sub(entry.checked_at_unix_secs)
                    .is_some_and(|age| age < TTL)
            {
                continue;
            }
            changed = true;
            let etag = entry
                .etag
                .as_deref()
                .filter(|_| valid_rev(&entry.latest_rev));
            let result = tokio::select! {
                biased;
                _=cancel.cancelled()=>return false,
                response=provider.latest(repo,etag,cancel)=>response,
            };
            if cancel.is_cancelled() {
                return false;
            }
            match result {
                Ok(Some((rev, summary, tag))) if valid_rev(&rev) => {
                    entry.etag = tag;
                    entry.latest_label = rev[..10].to_owned();
                    entry.release_url = changes(repo, &rev);
                    entry.latest_rev = rev;
                    entry.summary = summary
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(240)
                        .collect();
                    entry.failed = false;
                }
                Ok(None) if etag.is_some() => entry.failed = false,
                _ => entry.failed = true,
            }
            entry.checked_at_unix_secs = now;
        }
        changed
    }
}

type Response = Result<Option<(String, String, Option<String>)>, ()>;
#[async_trait::async_trait]
trait Provider: Sync {
    async fn latest(&self, repo: &Repo, etag: Option<&str>, cancel: &CancellationToken)
        -> Response;
}
struct Github;
#[async_trait::async_trait]
impl Provider for Github {
    async fn latest(
        &self,
        repo: &Repo,
        etag: Option<&str>,
        cancel: &CancellationToken,
    ) -> Response {
        use reqwest::header::{ETAG, IF_NONE_MATCH};
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("HinomoStudio")
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| ())?;
        let mut request = client.get(format!(
            "https://api.github.com/repos/{}/commits/{}",
            repo.name, repo.branch
        ));
        if let Some(value) = etag {
            request = request.header(IF_NONE_MATCH, value)
        }
        if cancel.is_cancelled() {
            return Err(());
        }
        let mut response = request.send().await.map_err(|_| ())?;
        match response.status().as_u16() {
            304 => return Ok(None),
            200 => {}
            _ => return Err(()),
        }
        let tag = response
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| ())? {
            if body.len() + chunk.len() > 8 * 1024 * 1024 {
                return Err(());
            }
            body.extend_from_slice(&chunk);
        }
        let value: serde_json::Value = serde_json::from_slice(&body).map_err(|_| ())?;
        Ok(Some((
            value["sha"].as_str().ok_or(())?.into(),
            value["commit"]["message"].as_str().ok_or(())?.into(),
            tag,
        )))
    }
}

pub async fn check(
    data: &Path,
    privacy: &UpdatePrivacy,
    private: bool,
    manual: bool,
) -> Result<Report, InstallerError> {
    let cancel = privacy.token(private, manual);
    let _guard = LOCK.lock().await;
    let mut cache = Cache::load(data)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if cache
        .refresh(&Github, now, &cancel, manual, offline())
        .await
        && !cancel.is_cancelled()
    {
        if manual {
            cache.save(data)?;
        } else {
            cache.save_automatic(
                data,
                privacy,
                &cancel,
                #[cfg(test)]
                || {},
            )?;
        }
    }
    Ok(cache.report(offline() || cancel.is_cancelled()))
}

pub async fn set_auto(data: &Path, enabled: bool) -> Result<Report, InstallerError> {
    let _guard = LOCK.lock().await;
    let mut cache = Cache::load(data)?;
    cache.auto_check_updates = enabled;
    cache.save(data)?;
    Ok(cache.report(offline()))
}

pub async fn dismiss(data: &Path, id: &str, rev: &str) -> Result<Report, InstallerError> {
    let _guard = LOCK.lock().await;
    let mut cache = Cache::load(data)?;
    let report = cache.report(false);
    if !report
        .engines
        .get(id)
        .is_some_and(|u| u.status == "update_available_unverified" && u.latest_rev == rev)
    {
        return Err(InstallerError::UnknownEngine(id.into()));
    }
    cache.dismissed.insert(id.into(), rev.into());
    cache.save(data)?;
    Ok(cache.report(offline()))
}

pub fn change_url(id: &str, rev: &str) -> Option<String> {
    REPOS
        .iter()
        .find(|r| r.ids.contains(&id) && valid_rev(rev))
        .map(|r| changes(r, rev))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Mock {
        calls: AtomicUsize,
        fail: bool,
    }
    #[async_trait::async_trait]
    impl Provider for Mock {
        async fn latest(&self, repo: &Repo, etag: Option<&str>, _: &CancellationToken) -> Response {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if self.fail {
                return Err(());
            }
            if let Some(tag) = etag {
                assert_eq!(tag, "test");
                return Ok(None);
            }
            let rev = if repo.rev == PRO_REV {
                repo.rev.into()
            } else {
                "a".repeat(40)
            };
            Ok(Some((rev, "message\nbody".into(), Some("test".into()))))
        }
    }
    #[test]
    fn private_transition_after_sync_prevents_cache_persist() {
        for reopen in [false, true] {
            let tmp = tempfile::tempdir().unwrap();
            let data = tmp.path();
            let file = state_file(data, CACHE).unwrap();
            let privacy = UpdatePrivacy::default();
            let auto = privacy.token(false, false);
            let cache = Cache::load(data).unwrap();
            cache
                .save_automatic(data, &privacy, &auto, || {
                    let dir = file.parent().unwrap();
                    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
                    assert!(!file.exists());
                    std::thread::scope(|scope| {
                        scope.spawn(|| privacy.set_private(true)).join().unwrap();
                    });
                    assert!(!file.exists());
                    if reopen {
                        privacy.set_private(false);
                    }
                })
                .unwrap();
            assert!(!file.exists());
            assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 0);
            cache.save(data).unwrap();
            let original = fs::read(&file).unwrap();
            let mut changed = Cache::load(data).unwrap();
            changed.auto_check_updates = false;
            changed
                .save_automatic(data, &privacy, &auto, || {})
                .unwrap();
            assert_eq!(fs::read(&file).unwrap(), original);
            privacy.set_private(false);
            changed
                .save_automatic(data, &privacy, &privacy.token(false, false), || {})
                .unwrap();
            assert!(!Cache::load(data).unwrap().auto_check_updates);
        }
    }

    #[tokio::test]
    async fn private_transition_cancels_before_second_repository() {
        #[derive(Default)]
        struct SwitchOnFirst {
            privacy: UpdatePrivacy,
            calls: AtomicUsize,
        }
        #[async_trait::async_trait]
        impl Provider for SwitchOnFirst {
            async fn latest(
                &self,
                repo: &Repo,
                _: Option<&str>,
                _: &CancellationToken,
            ) -> Response {
                if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    self.privacy.set_private(true);
                }
                Ok(Some((repo.rev.to_owned(), "test".into(), None)))
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let mut cache = Cache::load(tmp.path()).unwrap();
        let provider = SwitchOnFirst::default();
        let auto = provider.privacy.token(false, false);
        assert!(!cache.refresh(&provider, 1, &auto, false, false).await);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        assert!(cache
            .repos
            .values()
            .all(|entry| entry.checked_at_unix_secs == 0));
        assert!(provider.privacy.token(false, false).is_cancelled());
        let manual = provider.privacy.token(true, true);
        assert!(cache.refresh(&provider, 2, &manual, true, false).await);
        assert_eq!(provider.calls.load(Ordering::SeqCst), 5);
        provider.privacy.set_private(false);
        assert!(auto.is_cancelled());
        assert!(!provider.privacy.token(false, false).is_cancelled());
    }

    #[tokio::test]
    async fn privacy_ttl_etag_dismiss_and_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let mut cache = Cache::load(data).unwrap();
        let mut mock = Mock {
            calls: AtomicUsize::new(0),
            fail: false,
        };
        let privacy = UpdatePrivacy::default();
        let auto = privacy.token(false, false);
        let manual = privacy.token(true, true);
        assert!(cache.auto_check_updates);
        assert!(
            !cache
                .refresh(&mock, 1, &privacy.token(true, false), false, false)
                .await
        );
        assert!(!cache.refresh(&mock, 1, &manual, true, true).await);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 0);
        assert!(cache.refresh(&mock, 1, &manual, true, false).await);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 4);
        assert_eq!(cache.report(false).engines.len(), 6);
        assert!(!cache.refresh(&mock, TTL, &auto, false, false).await);
        assert!(cache.refresh(&mock, TTL + 1, &auto, false, false).await);
        assert_eq!(mock.calls.load(Ordering::SeqCst), 8);
        let id = "upscale-seedvr2-3b";
        assert_eq!(cache.report(false).engines[id].summary, "message");
        assert_eq!(
            cache.report(false).engines["watermark-propainterx"].status,
            "up_to_date"
        );
        assert!(cache
            .report(true)
            .engines
            .values()
            .all(|u| u.status == "unavailable"));
        cache.save(data).unwrap();
        dismiss(data, id, &"a".repeat(40)).await.unwrap();
        set_auto(data, false).await.unwrap();
        cache = Cache::load(data).unwrap();
        assert_eq!(cache.report(false).engines[id].status, "dismissed");
        assert_eq!(
            cache.report(false).engines["upscale-seedvr2-7b"].status,
            "update_available_unverified"
        );
        assert!(!cache.refresh(&mock, TTL * 4, &auto, false, false).await);
        mock.fail = true;
        assert!(cache.refresh(&mock, TTL * 4, &manual, true, false).await);
        assert!(cache
            .report(false)
            .engines
            .values()
            .all(|u| u.status == "unavailable"));
        assert!(change_url(id, "../../other").is_none());
    }
}
