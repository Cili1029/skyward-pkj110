//! Read display information for the visible page. The UI keeps the package IDs
//! from Package Manager while this worker opens APKs on mounted partitions.

use crate::{apk_paths, apk_resources};
use skyward_sys::worker::Worker;
use skyward_ui::app::{App, AppThawMetadata, AppThawRequest};
use skyward_ui::Lang;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

/// How many packages' labels and icons stay in memory. An icon is a 28 dp
/// bitmap, so a few dozen of them are a few megabytes at most.
const KEPT: usize = 48;

struct Loading {
    request: AppThawRequest,
    cancel: Arc<AtomicBool>,
    worker: Worker<AppThawMetadata>,
    visible: Vec<AppThawMetadata>,
}

/// What this session has already read, in the order it was read. A page
/// revisited or a list refreshed shows its labels and icons at once instead of
/// opening the same APKs again.
#[derive(Default)]
struct Seen {
    entries: HashMap<String, (Lang, AppThawMetadata)>,
    order: VecDeque<String>,
}

impl Seen {
    fn get(&self, package: &str, lang: Lang) -> Option<&AppThawMetadata> {
        self.entries.get(package).filter(|(read, _)| *read == lang).map(|(_, metadata)| metadata)
    }

    fn insert(&mut self, lang: Lang, metadata: AppThawMetadata) {
        let package = metadata.package().to_owned();
        if self.entries.insert(package.clone(), (lang, metadata)).is_none() {
            self.order.push_back(package);
        }
        while self.order.len() > KEPT {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }
}

#[derive(Default)]
pub struct Reader {
    loading: Option<Loading>,
    submitted: Option<AppThawRequest>,
    factory: Arc<Mutex<apk_paths::FactoryCatalog>>,
    seen: Seen,
}

impl Reader {
    pub fn fd(&self) -> Option<RawFd> {
        self.loading.as_ref().map(|loading| loading.worker.fd())
    }

    pub fn update(&mut self, app: &mut App) {
        if self.loading.is_none() && !matches!(app.screen(), skyward_ui::app::Screen::AppThaw | skyward_ui::app::Screen::AppThawConfirm) {
            self.submitted = None;
            return;
        }
        let wanted = app.app_thaw_request();
        if let Some(mut loading) = self.loading.take() {
            if wanted.as_ref() != Some(&loading.request) {
                loading.cancel.store(true, Ordering::Relaxed);
                self.submitted = None;
            }
            let ended = loading.worker.ended();
            let updates = loading.worker.events();
            if !updates.is_empty() && !loading.cancel.load(Ordering::Relaxed) {
                for entry in &updates {
                    self.seen.insert(loading.request.lang, entry.clone());
                }
                loading.visible.extend(updates);
                app.set_app_thaw_metadata(&loading.request, loading.visible.clone());
            }
            // Dropping a Worker joins its thread. Wait for it off the input
            // path and coalesce any page changes into the latest request.
            if !ended {
                self.loading = Some(loading);
                return;
            }
        }
        if self.submitted == wanted {
            return;
        }
        self.submitted = wanted.clone();
        let Some(request) = wanted else { return };
        // Show what is already known before reading anything: the same page
        // opened again, or one of its apps, comes up without a wait.
        let mut shown = Vec::with_capacity(request.packages.len());
        let mut missing = Vec::new();
        for package in &request.packages {
            match self.seen.get(package, request.lang) {
                Some(metadata) => shown.push(metadata.clone()),
                None => missing.push(package.to_owned()),
            }
        }
        if !shown.is_empty() {
            app.set_app_thaw_metadata(&request, shown.clone());
        }
        if missing.is_empty() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let factory = self.factory.clone();
        let lang = request.lang.among("zh-CN", "zh-TW", "en");
        let started = Worker::start("app-icons", move |tell| {
            let paths = apk_paths::for_packages(&missing);
            let mut unresolved = HashSet::new();
            let display = |package: &str, files: &[std::path::PathBuf]| {
                let (label, png) = apk_resources::read_apks(files, package, lang);
                let png = png.or_else(|| crate::coloros_icon::read(package));
                tell.tell(AppThawMetadata::new(package.to_owned(), label, png.as_deref()));
            };
            for package in missing {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Some(files) = paths.get(&package) {
                    display(&package, files);
                } else {
                    unresolved.insert(package);
                }
            }
            if !unresolved.is_empty() {
                let mut catalog = factory.lock().unwrap_or_else(|err| err.into_inner());
                catalog.recover(&mut unresolved, || stop.load(Ordering::Relaxed), display);
            }
            for package in unresolved {
                if stop.load(Ordering::Relaxed) { return; }
                if let Some(png) = crate::coloros_icon::read(&package) {
                    tell.tell(AppThawMetadata::new(package, None, Some(&png)));
                }
            }
        });
        match started {
            Ok(worker) => self.loading = Some(Loading { request, cancel, worker, visible: shown }),
            Err(e) => eprintln!("could not start app icon reader: {e:#}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_a_cached_page_does_not_start_an_apk_worker() {
        use skyward_ui::app::{Data, Screen};
        let mut app = App::new(Screen::AppThaw, 480, 800, 1.0);
        app.state.app_thaw_available = true;
        app.state.data = Data::Open;
        app.set_thaw_apps(Some(Ok(vec!["example.app".into()])));
        let mut reader = Reader::default();
        reader.seen.insert(app.state.lang, AppThawMetadata::new("example.app".into(), Some("示例".into()), None));
        reader.update(&mut app);
        assert!(reader.submitted.is_some());
        assert!(reader.fd().is_none());
    }

    #[test]
    fn what_was_read_once_is_kept_for_its_language_and_bounded() {
        let mut seen = Seen::default();
        seen.insert(Lang::Hans, AppThawMetadata::new("a.test".into(), Some("甲".into()), None));
        assert_eq!(seen.get("a.test", Lang::Hans).unwrap().label(), Some("甲"));
        assert!(seen.get("a.test", Lang::En).is_none(), "a label is kept for the language it was read in");
        assert!(seen.get("b.test", Lang::Hans).is_none(), "a package never read has nothing");
        seen.insert(Lang::Hans, AppThawMetadata::new("a.test".into(), Some("乙".into()), None));
        assert_eq!(seen.get("a.test", Lang::Hans).unwrap().label(), Some("乙"), "a reread replaces the older value");
        for n in 0..KEPT + 4 {
            seen.insert(Lang::Hans, AppThawMetadata::new(format!("p{n}.test"), None, None));
        }
        assert!(seen.entries.len() <= KEPT, "the oldest entries make room for the newest");
        assert!(seen.get(&format!("p{}.test", KEPT + 3), Lang::Hans).is_some());
    }
}
