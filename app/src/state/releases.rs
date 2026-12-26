//! Looks for new versions of the app.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use client::{Error, Release};
use gpui::{App, AppContext, Context, Entity, Global, Task};
use serde_json::{Value, json};

use crate::storage;

/// Between two looks, while the app is open.
const PAUSE: Duration = Duration::from_secs(24 * 60 * 60);

/// Finds the last version. This blocks.
pub type Latest = Arc<dyn Fn() -> Result<Release, Error> + Send + Sync>;

/// The last version, if the human lets the app look for it.
pub struct Releases {
    latest: Latest,
    /// Where the choices are kept, if they are.
    file: Option<PathBuf>,
    is_enabled: bool,
    /// The last version that the human was told about.
    told: Option<String>,
    new: Option<Release>,
    /// Stops when dropped.
    _looking: Task<()>,
}

struct Shared(Entity<Releases>);

impl Global for Shared {}

/// Starts looking for new versions. Without this, the app never does.
pub fn init(latest: Latest, file: Option<PathBuf>, cx: &mut App) {
    let releases = cx.new(|cx| Releases::new(latest, file, cx));
    cx.set_global(Shared(releases));
}

/// `None` in the demo.
pub fn releases(cx: &App) -> Option<Entity<Releases>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl Releases {
    fn new(latest: Latest, file: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let text = file
            .as_ref()
            .and_then(|it| std::fs::read_to_string(it).ok());
        let kept: Value = text
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let is_enabled = kept["is_enabled"].as_bool().unwrap_or(true);
        Self {
            latest,
            file,
            is_enabled,
            told: kept["told"].as_str().map(str::to_owned),
            new: None,
            _looking: Self::look(is_enabled, cx),
        }
    }

    fn look(is_enabled: bool, cx: &Context<Self>) -> Task<()> {
        if !is_enabled {
            return Task::ready(());
        }
        cx.spawn(async move |this, cx| {
            while let Ok(latest) = this.read_with(cx, |this, _| Arc::clone(&this.latest)) {
                let found = cx.background_spawn(async move { latest() }).await;
                // Without a network, there is nothing to say: this is tried again later.
                if let Ok(release) = found {
                    let _ = this.update(cx, |this, cx| {
                        this.new = release.is_new().then_some(release);
                        cx.notify();
                    });
                }
                cx.background_executor().timer(PAUSE).await;
            }
        })
    }

    pub fn is_enabled(&self) -> bool {
        self.is_enabled
    }

    /// Whether to look for new versions. Fails if this can't be kept for the next time.
    pub fn enable(&mut self, is_enabled: bool, cx: &mut Context<Self>) -> std::io::Result<()> {
        self.is_enabled = is_enabled;
        self.new = None;
        self._looking = Self::look(is_enabled, cx);
        cx.notify();
        self.save()
    }

    /// The last version, if it is newer than the app.
    pub fn new_release(&self) -> Option<&Release> {
        self.new.as_ref()
    }

    /// The last version, the first time only.
    pub fn take_news(&mut self) -> Option<Release> {
        let new = self.new.clone()?;
        if self.told.as_ref() == Some(&new.version) {
            return None;
        }
        self.told = Some(new.version.clone());
        // Otherwise it is told again the next time.
        let _ = self.save();
        Some(new)
    }

    fn save(&self) -> std::io::Result<()> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let kept = json!({ "is_enabled": self.is_enabled, "told": self.told });
        storage::write(file, &format!("{kept:#}\n"))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn a_version_is_told_once(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("app-test-{}", uuid::Uuid::new_v4()));
        let file = folder.join("releases.json");
        let asked = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&asked);
        let latest: Latest = Arc::new(move || {
            // The first time, there is no network.
            if count.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(Error::Unreachable("offline".into()));
            }
            let version = "999.1.0".into();
            Ok(Release { version })
        });
        let start = |cx: &mut TestAppContext| {
            let (latest, file) = (Arc::clone(&latest), Some(file.clone()));
            let releases = cx.new(|cx| Releases::new(latest, file, cx));
            cx.run_until_parked();
            releases
        };
        let news = |releases: &Entity<Releases>, cx: &mut TestAppContext| {
            let new = releases.update(cx, |releases, _| releases.take_news());
            new.map(|release| release.version)
        };

        let releases = start(cx);
        assert_eq!(news(&releases, cx), None);
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();
        assert_eq!(news(&releases, cx).as_deref(), Some("999.1.0"));
        assert_eq!(news(&releases, cx), None);
        drop(releases);

        // Neither after a restart, but the settings still show it.
        let releases = start(cx);
        assert_eq!(news(&releases, cx), None);
        assert!(releases.read_with(cx, |it, _| it.new_release().is_some()));
        releases.update(cx, |it, cx| it.enable(false, cx)).unwrap();
        drop(releases);

        let before = asked.load(Ordering::Relaxed);
        let releases = start(cx);
        cx.executor().advance_clock(PAUSE);
        cx.run_until_parked();
        assert_eq!(asked.load(Ordering::Relaxed), before);
        assert!(releases.read_with(cx, |it, _| !it.is_enabled()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
