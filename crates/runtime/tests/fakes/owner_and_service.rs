//! Fake `Owner` and `Service` implementations and worker thread loop.

use super::*;

/// The tracked handle the runtime sees.
pub(super) struct Fake {
    name: &'static str,
    fakes: Arc<Fakes>,
    request_stop_fails: Option<&'static str>,
    await_cap: Option<Duration>,
    wait_for_sibling: Option<&'static str>,
    control: Sender<Command>,
    replies: Receiver<Reply>,
    handle: Handle,
    flags: Arc<Flags>,
    stopped_reply: bool,
    finished: bool,
    pending_ready_polls: usize,
    pending_started_polls: usize,
    polls_never_complete: NeverCompletes,
    instant_start: bool,
    reply_tx: Sender<Reply>,
    sets_quit: Option<(Arc<AtomicBool>, QuitAt)>,
    /// `(polls, pending polls)` of `poll_ready` and then of `poll_started`.
    ready_polls: (usize, usize),
    started_polls: (usize, usize),
}

impl Fake {
    pub(super) fn start(fakes: &Arc<Fakes>, name: &'static str, script: Script) -> Self {
        let (control, commands) = mpsc::channel();
        let (replies_tx, replies) = mpsc::channel();
        let flags = Arc::new(Flags {
            state: Mutex::new((false, false)),
            changed: Condvar::new(),
        });
        fakes
            .flags
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::clone(&flags));
        let request_stop_fails = script.request_stop_fails;
        let await_cap = script.await_cap;
        let wait_for_sibling = script.wait_for_sibling;
        let pending_ready_polls = script.pending_ready_polls;
        let pending_started_polls = script.pending_started_polls;
        let polls_never_complete = script.polls_never_complete;
        let instant_start = script.instant_start;
        let reply_tx = replies_tx.clone();
        let sets_quit = script.sets_quit.clone();
        let worker_flags = Arc::clone(&flags);
        let thread = thread::spawn(move || {
            work(&script, &commands, &replies_tx, &worker_flags);
        });
        let handle: Handle = Arc::new(Mutex::new(Some(thread)));
        fakes
            .workers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((name, Arc::clone(&handle)));
        Self {
            name,
            fakes: Arc::clone(fakes),
            request_stop_fails,
            await_cap,
            wait_for_sibling,
            control,
            replies,
            handle,
            flags,
            stopped_reply: false,
            finished: false,
            pending_ready_polls,
            pending_started_polls,
            polls_never_complete,
            instant_start,
            reply_tx,
            sets_quit,
            ready_polls: (0, 0),
            started_polls: (0, 0),
        }
    }

    fn note(&self, call: &str) {
        self.fakes.note(format!("{call} {}", self.name));
    }

    /// The budget an `await_*` really waits: its own, or the script's cap if that is shorter.
    fn budget(&self, within: Duration) -> Duration {
        self.await_cap.map_or(within, |cap| cap.min(within))
    }

    /// Waits at most `within` for a reply; the result of the call it answers.
    fn reply(&self, within: Duration) -> Result<Reply, OwnerError> {
        match self.replies.recv_timeout(within) {
            Ok(Reply::Failed(message)) => Err(OwnerError::Failed { message }),
            Ok(reply) => Ok(reply),
            Err(RecvTimeoutError::Timeout) => Err(OwnerError::Deadline),
            // The worker ended without a reply (it was cancelled while working).
            Err(RecvTimeoutError::Disconnected) => Err(OwnerError::Failed {
                message: format!("{} ended without replying", self.name),
            }),
        }
    }

    /// Sets the quit flag, if the script says to at this moment.
    fn set_quit_at(&self, at: QuitAt) {
        if let Some((flag, when)) = &self.sets_quit
            && *when == at
        {
            self.fakes.note(format!("set quit {}", self.name));
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Waits at most `within`, giving up early only if the fake is cancelled: the budget of a poll that
    /// has nothing to report is honoured to the end, so the caller reaches its deadline by waiting.
    fn pause(&self, within: Duration) {
        let give_up = Instant::now() + within;
        let mut state = self.flags.lock();
        while !state.1 {
            let left = give_up.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self
                .flags
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// One poll for the reply of the stage: `Pending` after the whole budget when there is none yet.
    fn poll(&mut self, within: Duration, ready: bool) -> Result<Progress, OwnerError> {
        {
            let mut polls = self
                .fakes
                .polls
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let entry = polls.entry(self.name).or_insert((0, 0));
            if ready {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
        }
        let (counts, pending_first, never) = if ready {
            (
                &mut self.ready_polls,
                self.pending_ready_polls,
                matches!(
                    self.polls_never_complete,
                    NeverCompletes::Ready | NeverCompletes::Both
                ),
            )
        } else {
            (
                &mut self.started_polls,
                self.pending_started_polls,
                matches!(
                    self.polls_never_complete,
                    NeverCompletes::Started | NeverCompletes::Both
                ),
            )
        };
        counts.0 += 1;
        let gated = never || counts.0 <= pending_first;
        let result = if gated {
            Ok(Progress::Pending)
        } else {
            match self.replies.recv_timeout(within) {
                Ok(Reply::Failed(message)) => Err(OwnerError::Failed { message }),
                Ok(_) => Ok(Progress::Done),
                Err(RecvTimeoutError::Timeout) => Ok(Progress::Pending),
                Err(RecvTimeoutError::Disconnected) => Err(OwnerError::Failed {
                    message: format!("{} ended without replying", self.name),
                }),
            }
        };
        if matches!(result, Ok(Progress::Pending)) {
            if gated {
                self.pause(within);
            }
            let (counts, nth) = if ready {
                (
                    &mut self.ready_polls,
                    QuitAt::ReadyPending as fn(usize) -> QuitAt,
                )
            } else {
                (
                    &mut self.started_polls,
                    QuitAt::StartedPending as fn(usize) -> QuitAt,
                )
            };
            counts.1 += 1;
            let pending = counts.1;
            self.set_quit_at(nth(pending));
        } else {
            self.set_quit_at(if ready {
                QuitAt::ReadyResult
            } else {
                QuitAt::StartedResult
            });
        }
        result
    }

    /// Observes the worker thread really finished within `within` (zero looks once).
    fn observe_finished(&mut self, within: Duration) -> bool {
        self.finished = self.finished || wait_ended(&self.handle, within);
        self.finished
    }
}

impl Owner for Fake {
    fn name(&self) -> &str {
        self.name
    }

    fn wait_ready(&mut self, within: Duration) -> Result<(), OwnerError> {
        self.fakes.wait_note("wait_ready", self.name, within);
        self.reply(within).map(|_| ())
    }

    fn poll_ready(&mut self, within: Duration) -> Result<Progress, OwnerError> {
        self.poll(within, true)
    }

    fn request_start(&mut self) -> Result<(), OwnerError> {
        self.note("request_start");
        self.set_quit_at(QuitAt::RequestStart);
        if self.instant_start {
            let _ = self.reply_tx.send(Reply::Started);
        } else {
            let _ = self.control.send(Command::Start);
        }
        Ok(())
    }

    fn await_started(&mut self, within: Duration) -> Result<(), OwnerError> {
        self.fakes.wait_note("await_started", self.name, within);
        self.reply(self.budget(within)).map(|_| ())
    }

    fn poll_started(&mut self, within: Duration) -> Result<Progress, OwnerError> {
        self.poll(within, false)
    }

    /// Never waits: it notes the call and sends.
    fn request_stop(&mut self) -> Result<(), OwnerError> {
        self.note("request_stop");
        if let Some(message) = self.request_stop_fails {
            return Err(OwnerError::Failed {
                message: message.to_owned(),
            });
        }
        let _ = self.control.send(Command::Stop);
        Ok(())
    }

    fn await_stopped(&mut self, within: Duration) -> Result<(), OwnerError> {
        self.fakes.note(format!(
            "await_stopped {} zero_budget={}",
            self.name,
            within.is_zero()
        ));
        let begun = Instant::now();
        let within = self.budget(within);
        // Where the contract allows waiting (inside the budget), wait for the sibling's thread to
        // have really ended, so a later zero-budget observation of it is deterministic.
        if let Some(sibling) = self.wait_for_sibling
            && let Some(handle) = self.fakes.handle_of(sibling)
        {
            let _ = wait_ended(&handle, within);
        }
        if !self.stopped_reply {
            self.reply(within.saturating_sub(begun.elapsed()))?;
            self.stopped_reply = true;
        }
        // A reply alone is not completion: the thread must be observed finished, within the budget.
        if self.observe_finished(within.saturating_sub(begun.elapsed())) {
            Ok(())
        } else {
            Err(OwnerError::Deadline)
        }
    }

    /// Never waits: it notes the call, sets the flag and sends.
    fn cancel(&mut self) {
        self.note("cancel");
        self.flags.cancel();
        let _ = self.control.send(Command::Cancel);
    }

    fn wait_finished(&mut self, within: Duration) -> bool {
        let finished = self.observe_finished(within);
        self.note(if finished {
            "observed_finished"
        } else {
            "not_finished"
        });
        finished
    }
}

/// How a step ended.
enum Ended {
    Done,
    Failed(&'static str),
    /// Released by the test or cancelled: the worker just ends.
    Gone,
}

/// Blocks until released (or, with `ends_on_cancel`, cancelled), or [`HOLD`] has passed.
fn stay_stuck(ends_on_cancel: bool, flags: &Flags) {
    let give_up = Instant::now() + HOLD;
    let mut state = flags.lock();
    while !(state.0 || ends_on_cancel && state.1) {
        let left = give_up.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        state = flags
            .changed
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

fn run_step(step: Step, ends_on_cancel: bool, flags: &Flags) -> Ended {
    match step {
        Step::Done => Ended::Done,
        Step::Fail(message) | Step::FailThenStuck(message) => Ended::Failed(message),
        Step::Stuck => {
            stay_stuck(ends_on_cancel, flags);
            Ended::Gone
        }
    }
}

/// The worker's life: initialise, then serve `Start` and `Stop` until the end.
fn work(script: &Script, commands: &Receiver<Command>, replies: &Sender<Reply>, flags: &Flags) {
    match run_step(script.ready, script.ends_on_cancel, flags) {
        Ended::Done => {
            let _ = replies.send(Reply::Ready);
        }
        Ended::Failed(message) => {
            let _ = replies.send(Reply::Failed(message.to_owned()));
            return;
        }
        Ended::Gone => return,
    }
    while let Ok(command) = commands.recv_timeout(HOLD) {
        match command {
            Command::Cancel => {
                if script.ignores_cancel_when_idle {
                    stay_stuck(false, flags);
                }
                return;
            }
            Command::Start => {
                if !meets(script.start_meeting.as_ref(), replies) {
                    return;
                }
                match run_step(script.start, script.ends_on_cancel, flags) {
                    Ended::Done => {
                        let _ = replies.send(Reply::Started);
                    }
                    Ended::Failed(message) => {
                        let _ = replies.send(Reply::Failed(message.to_owned()));
                        return;
                    }
                    Ended::Gone => return,
                }
            }
            Command::Stop => {
                if !meets(script.stop_meeting.as_ref(), replies) {
                    return;
                }
                match run_step(script.stop, script.ends_on_cancel, flags) {
                    Ended::Done => {
                        let _ = replies.send(Reply::Stopped);
                    }
                    Ended::Failed(message) => {
                        let _ = replies.send(Reply::Failed(message.to_owned()));
                        if matches!(script.stop, Step::FailThenStuck(_)) {
                            stay_stuck(false, flags);
                        }
                    }
                    Ended::Gone => {}
                }
                return;
            }
        }
    }
}

/// Waits at the rendezvous, if there is one; a worker that is left waiting reports the failure.
fn meets(meeting: Option<&Arc<Rendezvous>>, replies: &Sender<Reply>) -> bool {
    match meeting {
        Some(meeting) if !meeting.meet() => {
            let _ = replies.send(Reply::Failed("the other request never arrived".to_owned()));
            false
        }
        _ => true,
    }
}

/// A service that logs its calls next to the owners', so their order can be asserted together.
pub(super) struct Svc {
    pub(super) name: &'static str,
    pub(super) fakes: Arc<Fakes>,
    pub(super) sets_quit: Option<Arc<AtomicBool>>,
    pub(super) fails_stop: bool,
    pub(super) start_delay: Duration,
}

impl Service for Svc {
    fn name(&self) -> &str {
        self.name
    }

    fn start(&mut self) -> Result<(), ServiceError> {
        self.fakes.note(format!("start {}", self.name));
        thread::sleep(self.start_delay);
        if let Some(flag) = &self.sets_quit {
            flag.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), ServiceError> {
        self.fakes.note(format!("stop {}", self.name));
        if self.fails_stop {
            return Err(ServiceError::new(format!("{} refused to stop", self.name)));
        }
        Ok(())
    }
}
