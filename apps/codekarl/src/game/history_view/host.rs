//! Background history query host, revision caching, and CSV export.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use ck_lua::ConfigValue;

use super::{Answer, Cache, ExportOutcome, Outcome, Request, View, graph, subjects};

/// What the owner publishes and the UI reads. Cheap to clone.
#[derive(Clone)]
pub(crate) struct Host {
    shared: Arc<Shared>,
}

struct Shared {
    view: Mutex<Option<Arc<View>>>,
    cache: Mutex<Cache>,
    answers: Mutex<VecDeque<Answer>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Host {
    pub(crate) fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            shared: Arc::new(Shared {
                view: Mutex::new(None),
                cache: Mutex::new(Cache::default()),
                answers: Mutex::new(VecDeque::new()),
                wake,
            }),
        }
    }

    /// Replaces the running history. `reset` is a load or a new game: the decoded years are dropped (rule 43).
    pub(in crate::game) fn publish(&self, view: View, reset: bool) {
        if reset {
            self.shared
                .cache
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .years
                .clear();
        }
        *self
            .shared
            .view
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(view));
    }

    fn view(&self) -> Option<Arc<View>> {
        self.shared
            .view
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The subjects and graphs now on offer (rule 42), read on the caller's thread.
    pub(crate) fn subjects(&self) -> Option<ConfigValue> {
        let view = self.view()?;
        Some(subjects(&view, &self.shared.cache))
    }

    /// Computes the graph on a thread of its own and queues the answer for [`take`](Self::take).
    pub(crate) fn request(&self, request: Request) {
        let shared = Arc::clone(&self.shared);
        let view = self.view();
        std::thread::spawn(move || {
            let answer = match view {
                Some(view) => graph(&view, &shared.cache, &request),
                None => Answer {
                    request: request.serial,
                    revision: 0,
                    budget: request.budget,
                    outcome: Outcome::NoRecords,
                    pop: None,
                },
            };
            shared
                .answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push_back(answer);
            (shared.wake)();
        });
    }

    /// Writes a chart table beside the saves, reusing an existing file when its bytes match and
    /// creating a new numbered file when the contents differ.
    pub(crate) fn export(&self, name: &str, bytes: &str) -> Result<ExportOutcome, String> {
        use std::io::Write;
        let view = self.view().ok_or("history unavailable")?;
        let directory = view.saves.join("exports");
        std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let mut slug = String::new();
        for ch in name.to_lowercase().chars() {
            if ch.is_alphanumeric() {
                slug.push(ch);
            } else if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
        }
        let slug = slug.trim_end_matches('-');
        let slug = if slug.is_empty() { "graph" } else { slug };
        for number in 1_u32.. {
            let filename = if number == 1 {
                format!("{slug}.csv")
            } else {
                format!("{slug}-{number}.csv")
            };
            let path = directory.join(&filename);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut file) => {
                    if let Err(error) = file.write_all(bytes.as_bytes()) {
                        drop(file);
                        let _ = std::fs::remove_file(&path);
                        return Err(error.to_string());
                    }
                    return Ok(ExportOutcome {
                        filename,
                        unchanged: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    if holds_exactly(&path, bytes.as_bytes()) {
                        return Ok(ExportOutcome {
                            filename,
                            unchanged: true,
                        });
                    }
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err("no available filename".into())
    }

    /// The answers that are ready, oldest first.
    pub(crate) fn take(&self) -> Vec<Answer> {
        self.shared
            .answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn cached_years(&self) -> usize {
        self.shared
            .cache
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// Whether `path` is a regular file holding exactly `bytes`.
///
/// Everything is asked of the one opened file, so a name that is replaced meanwhile is never followed or waited on, and a file that grows
/// is read no further than one byte past what is compared. Anything that cannot be opened or read is simply not a match.
fn holds_exactly(path: &std::path::Path, bytes: &[u8]) -> bool {
    use std::io::Read;
    let Ok(file) = crate::game::saves::open_regular(path) else {
        return false;
    };
    let Ok(length) = u64::try_from(bytes.len()) else {
        return false;
    };
    if !file.metadata().is_ok_and(|meta| meta.len() == length) {
        return false;
    }
    let mut held = Vec::with_capacity(bytes.len().saturating_add(1));
    file.take(length.saturating_add(1))
        .read_to_end(&mut held)
        .is_ok()
        && held == bytes
}
