use crate::App;
use gpui_util::ResultExt as _;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fmt,
    mem::DropGuard,
    panic::Location,
    rc::{Rc, Weak},
};

use super::AppResources;

/// External access to the application. Only shutdown manages its own effects.
pub(crate) struct AppCell {
    app: RefCell<App>,
    pub(super) resources: AppResources,
    borrow_origin: Cell<Option<BorrowOrigin>>,
    /// Updates requested while the app was borrowed, oldest first.
    deferred_updates: RefCell<VecDeque<Box<dyn FnOnce(&mut App)>>>,
}

type BorrowOrigin = (&'static Location<'static>, &'static str);

/// Why a scoped application read or update could not start.
pub enum AppAccessError {
    /// The last strong application handle was dropped.
    Released,
    /// The application is waiting for its shutdown futures.
    Quitting,
    /// Another read or update holds an incompatible borrow.
    Borrowed {
        /// Location and kind of the attempted borrow.
        attempted: BorrowOrigin,
        /// First borrow in the conflicting group, if known.
        origin: Option<BorrowOrigin>,
    },
}

impl fmt::Display for AppAccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ((attempted, kind), origin) = match self {
            Self::Released => return formatter.write_str("app was released"),
            Self::Quitting => return formatter.write_str("app is quitting"),
            Self::Borrowed { attempted, origin } => (attempted, origin),
        };
        write!(
            formatter,
            "RefCell already borrowed: attempted {kind} App borrow at {attempted}; "
        )?;
        match origin {
            Some((origin, existing_kind)) => write!(
                formatter,
                "existing {existing_kind} borrow group began at {origin}"
            ),
            None => write!(formatter, "origin unavailable"),
        }
    }
}

impl fmt::Debug for AppAccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

impl std::error::Error for AppAccessError {}

impl AppCell {
    pub(super) fn new(app: App) -> Self {
        Self {
            resources: app.resources.clone(),
            app: RefCell::new(app),
            borrow_origin: Cell::new(None),
            deferred_updates: RefCell::default(),
        }
    }

    #[track_caller]
    pub(crate) fn read<R>(&self, read: impl FnOnce(&App) -> R) -> R {
        self.try_read(read).unwrap()
    }

    #[track_caller]
    pub(crate) fn try_read<R>(&self, read: impl FnOnce(&App) -> R) -> Result<R, AppAccessError> {
        self.check_available()?;
        let attempted = (Location::caller(), "shared");
        let starts_borrow_group = self.app.try_borrow_mut().is_ok();
        let app = self
            .app
            .try_borrow()
            .map_err(|_| AppAccessError::Borrowed {
                attempted,
                origin: self.borrow_origin.get(),
            })?;
        if starts_borrow_group {
            self.borrow_origin.set(Some(attempted));
        }
        let _trace = trace_borrow();
        Ok(read(&app))
    }

    #[track_caller]
    pub(crate) fn update<R>(&self, update: impl FnOnce(&mut App) -> R) -> R {
        self.try_update(update).unwrap()
    }

    #[track_caller]
    pub(crate) fn try_update<R>(
        &self,
        update: impl FnOnce(&mut App) -> R,
    ) -> Result<R, AppAccessError> {
        self.try_with_mut(|cx| cx.update(update))
    }

    #[track_caller]
    pub(super) fn try_shutdown(&self) -> bool {
        self.try_with_mut(App::shutdown).is_ok()
    }

    /// Runs `update` right away if the app is available. While the app is
    /// borrowed, runs it from the foreground executor instead. Updates run in the
    /// order they were requested, and are dropped once the app is quitting.
    pub(crate) fn update_or_defer(self: &Rc<Self>, update: impl FnOnce(&mut App) + 'static) {
        self.deferred_updates
            .borrow_mut()
            .push_back(Box::new(update));
        if self.run_deferred_updates().is_err() {
            let app = Rc::downgrade(self);
            self.resources
                .foreground_executor
                .spawn(async move {
                    if let Some(app) = app.upgrade() {
                        app.run_deferred_updates().log_err();
                    }
                })
                .detach();
        }
    }

    /// Fails while the app is borrowed, leaving the remaining updates queued.
    fn run_deferred_updates(&self) -> Result<(), AppAccessError> {
        while !self.deferred_updates.borrow().is_empty() {
            let result = self.try_update(|cx| {
                let update = self.deferred_updates.borrow_mut().pop_front();
                if let Some(update) = update {
                    update(cx);
                }
            });
            match result {
                Ok(()) => {}
                Err(AppAccessError::Quitting | AppAccessError::Released) => {
                    // Dropping an update can request another one, so release the queue first.
                    let skipped = self.deferred_updates.take();
                    drop(skipped);
                }
                Err(error @ AppAccessError::Borrowed { .. }) => return Err(error),
            }
        }
        Ok(())
    }

    /// Returns a platform callback that updates the app with [`Self::update_or_defer`].
    pub(crate) fn callback(
        self: &Rc<Self>,
        mut update: impl FnMut(&mut App) + 'static,
    ) -> Box<dyn FnMut()> {
        let mut callback = Self::event_callback(Rc::downgrade(self), move |(), cx| update(cx));
        Box::new(move || callback(()))
    }

    /// Like [`Self::callback`], for platform callbacks that receive an event.
    pub(crate) fn event_callback<Event: 'static>(
        app: Weak<Self>,
        update: impl FnMut(Event, &mut App) + 'static,
    ) -> Box<dyn FnMut(Event)> {
        let update = Rc::new(RefCell::new(update));
        Box::new(move |event| {
            if let Some(app) = app.upgrade() {
                let update = update.clone();
                app.update_or_defer(move |cx| (update.borrow_mut())(event, cx));
            }
        })
    }

    #[track_caller]
    fn try_with_mut<R>(&self, f: impl FnOnce(&mut App) -> R) -> Result<R, AppAccessError> {
        self.check_available()?;
        let attempted = (Location::caller(), "mutable");
        let mut app = self
            .app
            .try_borrow_mut()
            .map_err(|_| AppAccessError::Borrowed {
                attempted,
                origin: self.borrow_origin.get(),
            })?;
        self.borrow_origin.set(Some(attempted));
        let _trace = trace_borrow();
        Ok(f(&mut app))
    }

    fn check_available(&self) -> Result<(), AppAccessError> {
        if self.resources.quitting.get() {
            return Err(AppAccessError::Quitting);
        }
        Ok(())
    }
}

fn trace_borrow() -> Option<impl Drop> {
    option_env!("TRACK_THREAD_BORROWS")?;
    let thread_id = std::thread::current().id();
    eprintln!("borrowed {thread_id:?}");
    Some(DropGuard::new(thread_id, |thread_id| {
        eprintln!("dropped borrow from {thread_id:?}");
    }))
}
