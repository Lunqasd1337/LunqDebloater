use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::error::CoreError;

type Job = Box<dyn FnOnce() + Send + 'static>;

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init_mta() -> Result<Self, CoreError> {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK (0) or S_FALSE (1) means we must balance with CoUninitialize.
        // RPC_E_CHANGED_MODE (0x80010106) means the thread is already initialized in another mode.
        if hr.is_ok() {
            Ok(Self {
                should_uninit: true,
            })
        } else {
            Err(CoreError::Platform(format!(
                "CoInitializeEx(COINIT_MULTITHREADED) failed: 0x{:08X}",
                hr.0 as u32
            )))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// Dedicated OS thread initialized in COM Multi-Threaded Apartment (`COINIT_MULTITHREADED`).
/// All WinRT `PackageManager` calls and short RAII `TrustedInstaller` scopes execute here
/// to avoid UI STA deadlocks and token impersonation leaks onto async thread pools.
pub struct ComWorker {
    tx: Mutex<Option<Sender<Job>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl ComWorker {
    pub fn new() -> Result<Self, CoreError> {
        let (tx, rx) = mpsc::channel::<Job>();
        let (init_tx, init_rx) = mpsc::channel::<Result<(), CoreError>>();

        let handle = thread::Builder::new()
            .name("lunq-com-mta".to_string())
            .spawn(move || {
                let _com_guard = match ComGuard::init_mta() {
                    Ok(guard) => {
                        let _ = init_tx.send(Ok(()));
                        guard
                    }
                    Err(err) => {
                        let _ = init_tx.send(Err(err));
                        return;
                    }
                };

                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .map_err(|err| CoreError::Platform(format!("Failed to spawn COM MTA worker: {err}")))?;

        init_rx.recv().map_err(|_| CoreError::ComWorkerClosed)??;

        Ok(Self {
            tx: Mutex::new(Some(tx)),
            handle: Mutex::new(Some(handle)),
        })
    }

    /// Runs `f` synchronously on the dedicated COM MTA worker thread and returns its output.
    /// Allows non-`'static` borrows safely by blocking until `f` finishes.
    pub fn exec<F, R>(&self, f: F) -> Result<R, CoreError>
    where
        F: FnOnce() -> R + Send,
        R: Send,
    {
        let pair: Arc<(Mutex<Option<R>>, Condvar)> = Arc::new((Mutex::new(None), Condvar::new()));
        let pair_clone = Arc::clone(&pair);

        // SAFETY: We wait on `pair` until the closure completes before returning,
        // so any borrowed references captured by `f` remain valid for the duration of execution.
        let job_box: Box<dyn FnOnce() + Send> = Box::new(move || {
            let result = f();
            let (lock, cvar) = &*pair_clone;
            if let Ok(mut guard) = lock.lock() {
                *guard = Some(result);
                cvar.notify_one();
            }
        });
        let job_static: Job = unsafe { std::mem::transmute(job_box) };

        {
            let guard = self.tx.lock().map_err(|_| CoreError::ComWorkerClosed)?;
            let sender = guard.as_ref().ok_or(CoreError::ComWorkerClosed)?;
            sender
                .send(job_static)
                .map_err(|_| CoreError::ComWorkerClosed)?;
        }

        let (lock, cvar) = &*pair;
        let mut res_guard = lock.lock().map_err(|_| CoreError::ComWorkerClosed)?;
        while res_guard.is_none() {
            res_guard = cvar
                .wait(res_guard)
                .map_err(|_| CoreError::ComWorkerClosed)?;
        }
        res_guard.take().ok_or(CoreError::ComWorkerClosed)
    }
}

impl Drop for ComWorker {
    fn drop(&mut self) {
        if let Ok(mut tx_guard) = self.tx.lock() {
            tx_guard.take();
        }
        if let Ok(mut handle_guard) = self.handle.lock() {
            if let Some(handle) = handle_guard.take() {
                let _ = handle.join();
            }
        }
    }
}
