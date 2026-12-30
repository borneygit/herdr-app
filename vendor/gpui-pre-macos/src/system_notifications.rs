//! System notifications through the `UNUserNotificationCenter` API.
//!
//! Everything here runs lazily: nothing touches the notification center (and
//! so nothing can trigger the authorization prompt or the framework's
//! not-in-a-bundle abort) until the application posts a notification or
//! registers a response callback.
//!
//! Notification-center calls can synchronously wait for the macOS service.
//! A single worker owns the center so those waits never block the UI, while
//! preserving the order of posting and dismissing notifications.

// HERDR: sequence authorization checks/requests before delivery, retry on error/denial,
// time out stalled callbacks, and report errors back to callers.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use block2::RcBlock;
use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gpui::{
    BackgroundExecutor, ForegroundExecutor, SharedString, SystemNotification,
    SystemNotificationAction, SystemNotificationResponse, Task,
};
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_foundation::{NSArray, NSBundle, NSError, NSObject, NSObjectProtocol, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationDefaultActionIdentifier,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSettings, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

type ResponseCallback = Rc<RefCell<Option<Box<dyn FnMut(SystemNotificationResponse)>>>>;
type DeliveryResult = Result<(), SharedString>;
type CompletionSender = oneshot::Sender<DeliveryResult>;

const MAX_PENDING_SHOWS: usize = 64;
const DENIED_MESSAGE: &str = "system notification authorization denied; enable notifications for Orbit in System Settings > Notifications";
const NOT_IN_BUNDLE_MESSAGE: &str =
    "system notifications disabled: Orbit is not running from a macOS .app bundle";
const SETTINGS_TIMEOUT_MESSAGE: &str = "timed out querying macOS notification settings";
const AUTH_TIMEOUT_MESSAGE: &str = "timed out waiting for macOS notification permission approval";
const ADD_TIMEOUT_MESSAGE: &str = "timed out delivering macOS system notification";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AuthorizationStatus {
    NotDetermined,
    Denied,
    Authorized,
    Provisional,
    Ephemeral,
}

#[derive(Clone, Copy, Debug)]
struct WorkerTimeouts {
    settings: Duration,
    auth: Duration,
    add: Duration,
}

impl Default for WorkerTimeouts {
    fn default() -> Self {
        Self {
            settings: Duration::from_secs(10),
            auth: Duration::from_secs(25),
            add: Duration::from_secs(10),
        }
    }
}

trait NotificationBackend {
    fn get_authorization_status(
        &mut self,
        on_complete: Box<dyn FnOnce(AuthorizationStatus) + Send>,
    );
    fn request_authorization(
        &mut self,
        on_complete: Box<dyn FnOnce(Result<bool, SharedString>) + Send>,
    );
    fn add_notification(
        &mut self,
        notification: &SystemNotification,
        on_complete: Box<dyn FnOnce(DeliveryResult) + Send>,
    );
    fn dismiss(&mut self, tag: &str);
}

#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) enum NotificationCommand {
    Show(SystemNotification),
    Dismiss(SharedString),
}

pub(crate) enum WorkerEvent {
    Command(NotificationCommand, CompletionSender),
    SettingsChecked {
        generation: u64,
        status: AuthorizationStatus,
    },
    AuthCompleted {
        generation: u64,
        result: Result<bool, SharedString>,
    },
    AddCompleted {
        request_id: u64,
        result: DeliveryResult,
    },
}

#[derive(Clone, Copy, Debug)]
enum AuthPhase {
    Idle,
    CheckingSettings { generation: u64, deadline: Instant },
    RequestingAuthorization { generation: u64, deadline: Instant },
}

struct PendingShow {
    notification: SystemNotification,
    waiters: Vec<CompletionSender>,
}

struct InFlightAdd {
    deadline: Instant,
    waiters: Vec<CompletionSender>,
}

struct NotificationWorker<B: NotificationBackend> {
    backend: B,
    events_tx: Sender<WorkerEvent>,
    timeouts: WorkerTimeouts,
    phase: AuthPhase,
    next_generation: u64,
    next_request_id: u64,
    pending_shows: Vec<PendingShow>,
    in_flight_adds: HashMap<u64, InFlightAdd>,
}

impl<B: NotificationBackend> NotificationWorker<B> {
    fn new(backend: B, events_tx: Sender<WorkerEvent>, timeouts: WorkerTimeouts) -> Self {
        Self {
            backend,
            events_tx,
            timeouts,
            phase: AuthPhase::Idle,
            next_generation: 0,
            next_request_id: 0,
            pending_shows: Vec::new(),
            in_flight_adds: HashMap::new(),
        }
    }

    fn run(mut self, receiver: Receiver<WorkerEvent>) {
        loop {
            let next_event = match self.next_deadline() {
                Some(deadline) => {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    match receiver.recv_timeout(wait) {
                        Ok(event) => Some(event),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
                None => match receiver.recv() {
                    Ok(event) => Some(event),
                    Err(_) => break,
                },
            };

            if let Some(event) = next_event {
                self.handle_event(event);
            } else {
                self.expire_deadlines(Instant::now());
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let phase_deadline = match self.phase {
            AuthPhase::Idle => None,
            AuthPhase::CheckingSettings { deadline, .. }
            | AuthPhase::RequestingAuthorization { deadline, .. } => Some(deadline),
        };
        self.in_flight_adds
            .values()
            .map(|entry| entry.deadline)
            .chain(phase_deadline)
            .min()
    }

    fn handle_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::Command(NotificationCommand::Show(notification), completed) => {
                self.handle_show(notification, completed);
            }
            WorkerEvent::Command(NotificationCommand::Dismiss(tag), completed) => {
                self.handle_dismiss(&tag, completed);
            }
            WorkerEvent::SettingsChecked { generation, status } => {
                self.handle_settings_checked(generation, status);
            }
            WorkerEvent::AuthCompleted { generation, result } => {
                self.handle_auth_completed(generation, result);
            }
            WorkerEvent::AddCompleted { request_id, result } => {
                self.handle_add_completed(request_id, result);
            }
        }
    }

    fn handle_show(&mut self, notification: SystemNotification, completed: CompletionSender) {
        self.enqueue_show(notification, completed);
        if matches!(self.phase, AuthPhase::Idle) {
            self.begin_settings_check();
        }
    }

    fn enqueue_show(&mut self, notification: SystemNotification, completed: CompletionSender) {
        if let Some(existing) = self
            .pending_shows
            .iter_mut()
            .find(|entry| entry.notification.tag == notification.tag)
        {
            existing.notification = notification;
            existing.waiters.push(completed);
            return;
        }
        if self.pending_shows.len() >= MAX_PENDING_SHOWS {
            let dropped = self.pending_shows.remove(0);
            Self::resolve_waiters(
                dropped.waiters,
                Err("system notification queue full; dropped older notification".into()),
            );
        }
        self.pending_shows.push(PendingShow {
            notification,
            waiters: vec![completed],
        });
    }

    fn begin_settings_check(&mut self) {
        self.next_generation += 1;
        let generation = self.next_generation;
        self.phase = AuthPhase::CheckingSettings {
            generation,
            deadline: Instant::now() + self.timeouts.settings,
        };
        let events_tx = self.events_tx.clone();
        self.backend
            .get_authorization_status(Box::new(move |status| {
                let _ = events_tx.send(WorkerEvent::SettingsChecked { generation, status });
            }));
    }

    fn begin_authorization_request(&mut self) {
        self.next_generation += 1;
        let generation = self.next_generation;
        self.phase = AuthPhase::RequestingAuthorization {
            generation,
            deadline: Instant::now() + self.timeouts.auth,
        };
        let events_tx = self.events_tx.clone();
        self.backend.request_authorization(Box::new(move |result| {
            let _ = events_tx.send(WorkerEvent::AuthCompleted { generation, result });
        }));
    }

    fn handle_dismiss(&mut self, tag: &str, completed: CompletionSender) {
        let mut i = 0;
        while i < self.pending_shows.len() {
            if self.pending_shows[i].notification.tag.as_ref() == tag {
                let removed = self.pending_shows.remove(i);
                Self::resolve_waiters(removed.waiters, Ok(()));
            } else {
                i += 1;
            }
        }
        self.backend.dismiss(tag);
        let _ = completed.send(Ok(()));
    }

    fn handle_settings_checked(&mut self, generation: u64, status: AuthorizationStatus) {
        if !matches!(self.phase, AuthPhase::CheckingSettings { generation: active, .. } if active == generation)
        {
            return;
        }
        match status {
            AuthorizationStatus::Authorized
            | AuthorizationStatus::Provisional
            | AuthorizationStatus::Ephemeral => {
                self.phase = AuthPhase::Idle;
                self.flush_pending_shows();
            }
            AuthorizationStatus::NotDetermined => {
                self.begin_authorization_request();
            }
            AuthorizationStatus::Denied => {
                self.phase = AuthPhase::Idle;
                log::warn!("system notification authorization denied");
                self.fail_pending_shows(DENIED_MESSAGE.into());
            }
        }
    }

    fn handle_auth_completed(&mut self, generation: u64, result: Result<bool, SharedString>) {
        if !matches!(self.phase, AuthPhase::RequestingAuthorization { generation: active, .. } if active == generation)
        {
            return;
        }
        self.phase = AuthPhase::Idle;
        match result {
            Ok(true) => self.flush_pending_shows(),
            Ok(false) => {
                log::warn!("system notification authorization denied");
                self.fail_pending_shows(DENIED_MESSAGE.into());
            }
            Err(error) => {
                let message: SharedString =
                    format!("system notification authorization failed: {error}").into();
                log::warn!("{message}");
                self.fail_pending_shows(message);
            }
        }
    }

    fn flush_pending_shows(&mut self) {
        let pending = std::mem::take(&mut self.pending_shows);
        let deadline = Instant::now() + self.timeouts.add;
        for entry in pending {
            self.next_request_id += 1;
            let request_id = self.next_request_id;
            let events_tx = self.events_tx.clone();
            self.in_flight_adds.insert(
                request_id,
                InFlightAdd {
                    deadline,
                    waiters: entry.waiters,
                },
            );
            self.backend.add_notification(
                &entry.notification,
                Box::new(move |result| {
                    let _ = events_tx.send(WorkerEvent::AddCompleted { request_id, result });
                }),
            );
        }
    }

    fn fail_pending_shows(&mut self, error: SharedString) {
        for entry in self.pending_shows.drain(..) {
            Self::resolve_waiters(entry.waiters, Err(error.clone()));
        }
    }

    fn handle_add_completed(&mut self, request_id: u64, result: DeliveryResult) {
        let Some(entry) = self.in_flight_adds.remove(&request_id) else {
            return;
        };
        if let Err(error) = &result {
            log::warn!("failed to deliver system notification: {error}");
        }
        Self::resolve_waiters(entry.waiters, result);
    }

    fn expire_deadlines(&mut self, now: Instant) {
        match self.phase {
            AuthPhase::CheckingSettings { deadline, .. } if now >= deadline => {
                self.phase = AuthPhase::Idle;
                log::warn!("{SETTINGS_TIMEOUT_MESSAGE}");
                self.fail_pending_shows(SETTINGS_TIMEOUT_MESSAGE.into());
            }
            AuthPhase::RequestingAuthorization { deadline, .. } if now >= deadline => {
                self.phase = AuthPhase::Idle;
                log::warn!("{AUTH_TIMEOUT_MESSAGE}");
                self.fail_pending_shows(AUTH_TIMEOUT_MESSAGE.into());
            }
            AuthPhase::Idle
            | AuthPhase::CheckingSettings { .. }
            | AuthPhase::RequestingAuthorization { .. } => {}
        }

        let expired: Vec<u64> = self
            .in_flight_adds
            .iter()
            .filter_map(|(id, entry)| (now >= entry.deadline).then_some(*id))
            .collect();
        for id in expired {
            if let Some(entry) = self.in_flight_adds.remove(&id) {
                log::warn!("{ADD_TIMEOUT_MESSAGE}");
                Self::resolve_waiters(entry.waiters, Err(ADD_TIMEOUT_MESSAGE.into()));
            }
        }
    }

    fn resolve_waiters(waiters: Vec<CompletionSender>, result: DeliveryResult) {
        for waiter in waiters {
            let _ = waiter.send(result.clone());
        }
    }
}

pub(crate) struct SystemNotificationState {
    initialized: bool,
    init_error: Option<SharedString>,
    commands: Option<Sender<WorkerEvent>>,
    callback: ResponseCallback,
    /// The center's `delegate` property is weak; keeping the delegate retained
    /// here keeps response handling alive for the app's lifetime.
    _delegate: Option<Retained<NotificationResponseDelegate>>,
    _response_task: Option<Task<()>>,
}

impl SystemNotificationState {
    pub(crate) fn new() -> Self {
        Self {
            initialized: false,
            init_error: None,
            commands: None,
            callback: Rc::new(RefCell::new(None)),
            _delegate: None,
            _response_task: None,
        }
    }

    pub(crate) fn deliver(
        &mut self,
        foreground_executor: &ForegroundExecutor,
        background_executor: &BackgroundExecutor,
        notification: SystemNotification,
    ) -> Task<DeliveryResult> {
        self.initialize(foreground_executor);
        let Some(commands) = &self.commands else {
            return Task::ready(Err(self
                .init_error
                .clone()
                .unwrap_or_else(|| "system notifications unavailable".into())));
        };
        let (completed, completion) = oneshot::channel();
        if let Err(error) = commands.send(WorkerEvent::Command(
            NotificationCommand::Show(notification),
            completed,
        )) {
            let message: SharedString =
                format!("system notification worker disconnected: {error}").into();
            log::error!("{message}");
            return Task::ready(Err(message));
        }
        background_executor.spawn(async move {
            match completion.await {
                Ok(result) => result,
                Err(error) => {
                    let message: SharedString = format!(
                        "system notification worker stopped before completing a command: {error}"
                    )
                    .into();
                    log::error!("{message}");
                    Err(message)
                }
            }
        })
    }

    pub(crate) fn send(
        &mut self,
        foreground_executor: &ForegroundExecutor,
        background_executor: &BackgroundExecutor,
        command: NotificationCommand,
    ) -> Task<()> {
        self.initialize(foreground_executor);
        let Some(commands) = &self.commands else {
            return Task::ready(());
        };
        let (completed, completion) = oneshot::channel();
        if let Err(error) = commands.send(WorkerEvent::Command(command, completed)) {
            log::error!("system notification worker disconnected: {error}");
            return Task::ready(());
        }
        background_executor.spawn(async move {
            if let Err(error) = completion.await {
                log::error!(
                    "system notification worker stopped before completing a command: {error}"
                );
            }
        })
    }

    pub(crate) fn on_response(
        &mut self,
        executor: &ForegroundExecutor,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        self.initialize(executor);
        *self.callback.borrow_mut() = Some(callback);
    }

    fn initialize(&mut self, executor: &ForegroundExecutor) {
        if self.initialized {
            return;
        }
        self.initialized = true;

        // UserNotifications aborts outside an app bundle. Checking the bundle
        // does not contact the notification service.
        if NSBundle::mainBundle().bundleIdentifier().is_none() {
            log::warn!("{NOT_IN_BUNDLE_MESSAGE}");
            self.init_error = Some(NOT_IN_BUNDLE_MESSAGE.into());
            return;
        }

        let (sender, mut receiver) = mpsc::unbounded();
        // Install the delegate before returning so a response delivered right
        // after registration (e.g. the click that launched the app) has
        // somewhere to go. Setting the delegate doesn't wait on the
        // notification service, unlike the calls handled by the worker.
        let delegate = autoreleasepool(|_| {
            let delegate = NotificationResponseDelegate::new(sender);
            UNUserNotificationCenter::currentNotificationCenter()
                .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            delegate
        });
        self._delegate = Some(delegate);

        let (commands, pending_commands) = channel::<WorkerEvent>();
        let events_tx = commands.clone();
        let worker = std::thread::Builder::new()
            .name("system-notifications".into())
            .spawn(move || {
                let center = autoreleasepool(|_| NotificationCenter::new());
                NotificationWorker::new(center, events_tx, WorkerTimeouts::default())
                    .run(pending_commands);
            });
        if let Err(error) = worker {
            let message: SharedString =
                format!("failed to start system notification worker: {error}").into();
            log::error!("{message}");
            self.init_error = Some(message);
            return;
        }
        self.commands = Some(commands);

        // Responses arrive from the delegate on an arbitrary thread; this task
        // hands them to the registered callback on the main thread.
        let callback = self.callback.clone();
        self._response_task = Some(executor.spawn(async move {
            while let Some(response) = receiver.next().await {
                // Take the callback out for the call: it may re-enter the
                // platform (e.g. to dismiss the notification it was told
                // about) or replace itself.
                let taken = callback.borrow_mut().take();
                if let Some(mut taken) = taken {
                    taken(response);
                    callback.borrow_mut().get_or_insert(taken);
                }
            }
        }));
    }
}

fn format_ns_error(error: &NSError) -> SharedString {
    format!(
        "{} (domain={}, code={})",
        error.localizedDescription(),
        error.domain(),
        error.code()
    )
    .into()
}

fn map_authorization_status(status: UNAuthorizationStatus) -> AuthorizationStatus {
    match status {
        UNAuthorizationStatus::NotDetermined => AuthorizationStatus::NotDetermined,
        UNAuthorizationStatus::Denied => AuthorizationStatus::Denied,
        UNAuthorizationStatus::Authorized => AuthorizationStatus::Authorized,
        UNAuthorizationStatus::Provisional => AuthorizationStatus::Provisional,
        UNAuthorizationStatus::Ephemeral => AuthorizationStatus::Ephemeral,
        other => {
            log::warn!(
                "unknown UNAuthorizationStatus ({}); treating as denied",
                other.0
            );
            AuthorizationStatus::Denied
        }
    }
}

struct NotificationCenter {
    center: Retained<UNUserNotificationCenter>,
    /// The union of every action set registered so far. Categories are shared
    /// by notifications with identical actions because macOS replaces the
    /// entire registered set whenever a category is added.
    categories:
        HashMap<Vec<SystemNotificationAction>, (SharedString, Retained<UNNotificationCategory>)>,
}

impl NotificationCenter {
    fn new() -> Self {
        Self {
            center: UNUserNotificationCenter::currentNotificationCenter(),
            categories: HashMap::new(),
        }
    }

    fn register_category(&mut self, actions: &[SystemNotificationAction]) -> SharedString {
        if let Some((identifier, _category)) = self.categories.get(actions) {
            return identifier.clone();
        }

        let identifier = SharedString::from(format!(
            "gpui-system-notification-{}",
            self.categories.len()
        ));
        let platform_actions: Vec<Retained<UNNotificationAction>> = actions
            .iter()
            .map(|action| {
                UNNotificationAction::actionWithIdentifier_title_options(
                    &NSString::from_str(&action.id),
                    &NSString::from_str(&action.label),
                    UNNotificationActionOptions::empty(),
                )
            })
            .collect();
        let category =
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &NSString::from_str(&identifier),
                &NSArray::from_retained_slice(&platform_actions),
                &NSArray::new(),
                UNNotificationCategoryOptions::empty(),
            );

        self.categories
            .insert(actions.to_vec(), (identifier.clone(), category));
        let all: Vec<Retained<UNNotificationCategory>> = self
            .categories
            .values()
            .map(|(_identifier, category)| category.clone())
            .collect();
        self.center
            .setNotificationCategories(&NSSet::from_retained_slice(&all));
        identifier
    }
}

impl NotificationBackend for NotificationCenter {
    fn get_authorization_status(
        &mut self,
        on_complete: Box<dyn FnOnce(AuthorizationStatus) + Send>,
    ) {
        let on_complete = Mutex::new(Some(on_complete));
        let completion = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
            // SAFETY: `UNUserNotificationCenter` passes a valid `UNNotificationSettings`
            // pointer for the duration of the completion handler.
            let status =
                map_authorization_status(unsafe { settings.as_ref() }.authorizationStatus());
            if let Some(callback) = on_complete.lock().unwrap_or_else(|e| e.into_inner()).take() {
                callback(status);
            }
        });
        autoreleasepool(|_| {
            self.center
                .getNotificationSettingsWithCompletionHandler(&completion);
        });
    }

    fn request_authorization(
        &mut self,
        on_complete: Box<dyn FnOnce(Result<bool, SharedString>) + Send>,
    ) {
        let on_complete = Mutex::new(Some(on_complete));
        let completion = RcBlock::new(move |granted: Bool, error: *mut NSError| {
            // SAFETY: when non-null, `error` is a valid `NSError` for the
            // duration of the callback.
            let result = if let Some(error) = unsafe { error.as_ref() } {
                Err(format_ns_error(error))
            } else {
                Ok(granted.as_bool())
            };
            if let Some(callback) = on_complete.lock().unwrap_or_else(|e| e.into_inner()).take() {
                callback(result);
            }
        });
        autoreleasepool(|_| {
            self.center
                .requestAuthorizationWithOptions_completionHandler(
                    // Without Badge, macOS hides the Dock badge that mods set with setBadge.
                    UNAuthorizationOptions::Alert
                        | UNAuthorizationOptions::Sound
                        | UNAuthorizationOptions::Badge,
                    &completion,
                );
        });
    }

    fn add_notification(
        &mut self,
        notification: &SystemNotification,
        on_complete: Box<dyn FnOnce(DeliveryResult) + Send>,
    ) {
        autoreleasepool(|_| {
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(&notification.title));
            content.setBody(&NSString::from_str(&notification.body));
            if !notification.actions.is_empty() {
                let category_identifier = self.register_category(&notification.actions);
                content.setCategoryIdentifier(&NSString::from_str(&category_identifier));
            }

            // A nil trigger delivers immediately. Reusing the tag as the request
            // identifier makes a newer notification for the same tag replace the
            // older one.
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&notification.tag),
                &content,
                None,
            );
            let on_complete = Mutex::new(Some(on_complete));
            let completion = RcBlock::new(move |error: *mut NSError| {
                // SAFETY: when non-null, `error` is a valid `NSError` for the
                // duration of the callback.
                let result = if let Some(error) = unsafe { error.as_ref() } {
                    Err(format_ns_error(error))
                } else {
                    Ok(())
                };
                if let Some(callback) = on_complete.lock().unwrap_or_else(|e| e.into_inner()).take()
                {
                    callback(result);
                }
            });
            self.center
                .addNotificationRequest_withCompletionHandler(&request, Some(&completion));
        });
    }

    fn dismiss(&mut self, tag: &str) {
        autoreleasepool(|_| {
            let identifiers = NSArray::from_retained_slice(&[NSString::from_str(tag)]);
            self.center
                .removePendingNotificationRequestsWithIdentifiers(&identifiers);
            self.center
                .removeDeliveredNotificationsWithIdentifiers(&identifiers);
        });
    }
}

struct DelegateIvars {
    sender: mpsc::UnboundedSender<SystemNotificationResponse>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements and
    // `NotificationResponseDelegate` does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[ivars = DelegateIvars]
    struct NotificationResponseDelegate;

    unsafe impl NSObjectProtocol for NotificationResponseDelegate {}

    unsafe impl UNUserNotificationCenterDelegate for NotificationResponseDelegate {
        // Called when the user activates a delivered notification, possibly on
        // a non-main thread; the channel hop hands the response to the
        // foreground task holding the receiver.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive_notification_response(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &block2::DynBlock<dyn Fn()>,
        ) {
            let tag = response.notification().request().identifier().to_string();
            let action = response.actionIdentifier();
            // The other well-known identifier, `UNNotificationDismissActionIdentifier`,
            // is only delivered for categories opting into dismiss callbacks,
            // which we never request.
            let action_id = if &*action == unsafe { UNNotificationDefaultActionIdentifier } {
                None
            } else {
                Some(SharedString::from(action.to_string()))
            };
            self.ivars()
                .sender
                .unbounded_send(SystemNotificationResponse {
                    tag: SharedString::from(tag),
                    action_id,
                })
                .ok();
            completion_handler.call(());
        }

        // Without this, macOS suppresses banners while the app is frontmost.
        // Posting is the application's decision; whether the app is focused is
        // its criterion to apply, not the platform's.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present_notification(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler
                .call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
        }
    }
);

impl NotificationResponseDelegate {
    fn new(sender: mpsc::UnboundedSender<SystemNotificationResponse>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DelegateIvars { sender });
        // SAFETY: `NSObject`'s `init` is its designated initializer.
        unsafe { msg_send![super(this), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::FutureExt as _;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct FakeBackendState {
        events: Vec<String>,
        pending_settings: Vec<Box<dyn FnOnce(AuthorizationStatus) + Send>>,
        pending_auth: Vec<Box<dyn FnOnce(Result<bool, SharedString>) + Send>>,
        pending_adds: Vec<(SystemNotification, Box<dyn FnOnce(DeliveryResult) + Send>)>,
        dismissed: Vec<String>,
    }

    #[derive(Clone, Default)]
    struct FakeBackend(Arc<Mutex<FakeBackendState>>);

    impl FakeBackend {
        fn events(&self) -> Vec<String> {
            self.0.lock().unwrap().events.clone()
        }

        fn pending_settings_len(&self) -> usize {
            self.0.lock().unwrap().pending_settings.len()
        }

        fn pending_auth_len(&self) -> usize {
            self.0.lock().unwrap().pending_auth.len()
        }

        fn pending_adds_len(&self) -> usize {
            self.0.lock().unwrap().pending_adds.len()
        }

        fn complete_settings(&self, status: AuthorizationStatus) {
            let cb = self.0.lock().unwrap().pending_settings.remove(0);
            cb(status);
        }

        fn complete_auth(&self, result: Result<bool, SharedString>) {
            let cb = self.0.lock().unwrap().pending_auth.remove(0);
            cb(result);
        }

        fn complete_add(&self, result: DeliveryResult) {
            let (_, cb) = self.0.lock().unwrap().pending_adds.remove(0);
            cb(result);
        }

        fn added_notifications(&self) -> Vec<(String, String)> {
            self.0
                .lock()
                .unwrap()
                .pending_adds
                .iter()
                .map(|(n, _)| (n.tag.to_string(), n.title.to_string()))
                .collect()
        }

        fn dismissed(&self) -> Vec<String> {
            self.0.lock().unwrap().dismissed.clone()
        }
    }

    impl NotificationBackend for FakeBackend {
        fn get_authorization_status(
            &mut self,
            on_complete: Box<dyn FnOnce(AuthorizationStatus) + Send>,
        ) {
            let mut state = self.0.lock().unwrap();
            state.events.push("get_settings".into());
            state.pending_settings.push(on_complete);
        }

        fn request_authorization(
            &mut self,
            on_complete: Box<dyn FnOnce(Result<bool, SharedString>) + Send>,
        ) {
            let mut state = self.0.lock().unwrap();
            state.events.push("request_auth".into());
            state.pending_auth.push(on_complete);
        }

        fn add_notification(
            &mut self,
            notification: &SystemNotification,
            on_complete: Box<dyn FnOnce(DeliveryResult) + Send>,
        ) {
            let mut state = self.0.lock().unwrap();
            state
                .events
                .push(format!("add:{}:{}", notification.tag, notification.title));
            state.pending_adds.push((notification.clone(), on_complete));
        }

        fn dismiss(&mut self, tag: &str) {
            let mut state = self.0.lock().unwrap();
            state.events.push(format!("dismiss:{tag}"));
            state.dismissed.push(tag.to_owned());
        }
    }

    fn note(tag: &str, title: &str) -> SystemNotification {
        SystemNotification {
            tag: tag.to_owned().into(),
            title: title.to_owned().into(),
            body: "body".into(),
            actions: vec![],
        }
    }

    fn drain_events<B: NotificationBackend>(
        worker: &mut NotificationWorker<B>,
        rx: &Receiver<WorkerEvent>,
    ) {
        while let Ok(event) = rx.try_recv() {
            worker.handle_event(event);
        }
    }

    fn make_worker(
        timeouts: WorkerTimeouts,
    ) -> (
        FakeBackend,
        Sender<WorkerEvent>,
        Receiver<WorkerEvent>,
        NotificationWorker<FakeBackend>,
    ) {
        let backend = FakeBackend::default();
        let (tx, rx) = channel();
        let worker = NotificationWorker::new(backend.clone(), tx.clone(), timeouts);
        (backend, tx, rx, worker)
    }

    #[gpui::test]
    async fn test_notification_commands_do_not_wait_for_the_service(cx: &mut gpui::TestAppContext) {
        let (sender, receiver) = channel();
        let mut state = SystemNotificationState {
            initialized: true,
            commands: Some(sender),
            ..SystemNotificationState::new()
        };
        let notification = SystemNotification {
            tag: "thread".into(),
            title: "Finished".into(),
            body: "Ready for input".into(),
            actions: vec![],
        };

        // No service consumes commands until after every UI call has returned.
        let mut tasks = [
            state.send(
                &cx.foreground_executor,
                &cx.background_executor,
                NotificationCommand::Show(notification.clone()),
            ),
            state.send(
                &cx.foreground_executor,
                &cx.background_executor,
                NotificationCommand::Dismiss("thread".into()),
            ),
            state.send(
                &cx.foreground_executor,
                &cx.background_executor,
                NotificationCommand::Show(notification.clone()),
            ),
        ];
        for task in &mut tasks {
            assert!(task.now_or_never().is_none());
        }

        let (commands, completions): (Vec<_>, Vec<_>) = receiver
            .try_iter()
            .map(|event| match event {
                WorkerEvent::Command(command, completed) => (command, completed),
                _ => panic!("expected command event"),
            })
            .unzip();
        assert_eq!(
            commands,
            vec![
                NotificationCommand::Show(notification.clone()),
                NotificationCommand::Dismiss("thread".into()),
                NotificationCommand::Show(notification),
            ]
        );
        for completed in completions {
            completed
                .send(Ok(()))
                .expect("caller is waiting for completion");
        }
        for task in tasks {
            task.await;
        }
    }

    #[test]
    fn not_determined_waits_for_authorization_before_adding_notification() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (done_tx, mut done_rx) = oneshot::channel();
        worker.handle_show(note("t1", "Hello"), done_tx);

        assert_eq!(backend.events(), vec!["get_settings"]);
        assert_eq!(backend.pending_adds_len(), 0);
        assert_eq!(done_rx.try_recv().unwrap(), None);

        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);
        assert_eq!(backend.events(), vec!["get_settings", "request_auth"]);
        assert_eq!(backend.pending_adds_len(), 0);
        assert_eq!(done_rx.try_recv().unwrap(), None);

        backend.complete_auth(Ok(true));
        drain_events(&mut worker, &rx);
        assert_eq!(
            backend.events(),
            vec!["get_settings", "request_auth", "add:t1:Hello"]
        );
        assert_eq!(done_rx.try_recv().unwrap(), None);

        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);
        assert_eq!(done_rx.try_recv().unwrap(), Some(Ok(())));
    }

    #[test]
    fn denied_authorization_fails_and_retries_after_user_enables_notifications() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (first_tx, mut first_rx) = oneshot::channel();
        worker.handle_show(note("t1", "First"), first_tx);

        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);
        backend.complete_auth(Ok(false));
        drain_events(&mut worker, &rx);

        let err = first_rx.try_recv().unwrap().unwrap().unwrap_err();
        assert!(err.contains("denied"), "unexpected error: {err}");
        assert_eq!(backend.pending_adds_len(), 0);

        let (second_tx, mut second_rx) = oneshot::channel();
        worker.handle_show(note("t2", "Retry"), second_tx);
        assert_eq!(
            backend.events(),
            vec!["get_settings", "request_auth", "get_settings"]
        );

        backend.complete_settings(AuthorizationStatus::Authorized);
        drain_events(&mut worker, &rx);
        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);

        assert_eq!(second_rx.try_recv().unwrap(), Some(Ok(())));
        assert_eq!(
            backend.events(),
            vec![
                "get_settings",
                "request_auth",
                "get_settings",
                "add:t2:Retry"
            ]
        );
    }

    #[test]
    fn transient_authorization_error_recovers_on_next_show() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (first_tx, mut first_rx) = oneshot::channel();
        worker.handle_show(note("t1", "First"), first_tx);

        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);
        backend.complete_auth(Err("UNError (domain=UNErrorDomain, code=1)".into()));
        drain_events(&mut worker, &rx);

        let err = first_rx.try_recv().unwrap().unwrap().unwrap_err();
        assert!(err.contains("UNErrorDomain"), "unexpected error: {err}");
        assert!(err.contains("code=1"), "unexpected error: {err}");

        let (second_tx, mut second_rx) = oneshot::channel();
        worker.handle_show(note("t2", "Second"), second_tx);
        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);
        backend.complete_auth(Ok(true));
        drain_events(&mut worker, &rx);
        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);

        assert_eq!(second_rx.try_recv().unwrap(), Some(Ok(())));
        assert_eq!(backend.pending_auth_len(), 0);
        assert_eq!(backend.pending_settings_len(), 0);
    }

    #[test]
    fn already_denied_settings_recheck_without_reprompting_and_recover_when_enabled() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (first_tx, mut first_rx) = oneshot::channel();
        worker.handle_show(note("t1", "First"), first_tx);
        backend.complete_settings(AuthorizationStatus::Denied);
        drain_events(&mut worker, &rx);

        let err = first_rx.try_recv().unwrap().unwrap().unwrap_err();
        assert!(err.contains("System Settings"), "unexpected error: {err}");
        assert_eq!(backend.events(), vec!["get_settings"]);

        let (second_tx, mut second_rx) = oneshot::channel();
        worker.handle_show(note("t2", "Second"), second_tx);
        backend.complete_settings(AuthorizationStatus::Provisional);
        drain_events(&mut worker, &rx);
        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);

        assert_eq!(second_rx.try_recv().unwrap(), Some(Ok(())));
        assert_eq!(
            backend.events(),
            vec!["get_settings", "get_settings", "add:t2:Second"]
        );
    }

    #[test]
    fn pending_shows_coalesce_same_tag_and_dismiss_cancels_before_add() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (t1_v1_tx, mut t1_v1_rx) = oneshot::channel();
        let (t1_v2_tx, mut t1_v2_rx) = oneshot::channel();
        let (t2_tx, mut t2_rx) = oneshot::channel();
        let (dismiss_tx, mut dismiss_rx) = oneshot::channel();

        worker.handle_show(note("t1", "V1"), t1_v1_tx);
        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);

        worker.handle_show(note("t1", "V2"), t1_v2_tx);
        worker.handle_show(note("t2", "Old"), t2_tx);
        worker.handle_dismiss("t2", dismiss_tx);

        // Dismiss executes immediately without waiting for auth.
        assert_eq!(backend.dismissed(), vec!["t2"]);
        assert_eq!(dismiss_rx.try_recv().unwrap(), Some(Ok(())));
        assert_eq!(t2_rx.try_recv().unwrap(), Some(Ok(())));

        backend.complete_auth(Ok(true));
        drain_events(&mut worker, &rx);
        assert_eq!(
            backend.added_notifications(),
            vec![("t1".into(), "V2".into())]
        );

        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);
        assert_eq!(t1_v1_rx.try_recv().unwrap(), Some(Ok(())));
        assert_eq!(t1_v2_rx.try_recv().unwrap(), Some(Ok(())));
    }

    #[test]
    fn authorization_timeout_fails_and_ignores_stale_callback_allowing_retry() {
        let timeouts = WorkerTimeouts {
            settings: Duration::from_millis(20),
            auth: Duration::from_millis(20),
            add: Duration::from_millis(20),
        };
        let (backend, _tx, rx, mut worker) = make_worker(timeouts);
        let (first_tx, mut first_rx) = oneshot::channel();
        worker.handle_show(note("t1", "First"), first_tx);

        backend.complete_settings(AuthorizationStatus::NotDetermined);
        drain_events(&mut worker, &rx);
        worker.expire_deadlines(Instant::now() + Duration::from_millis(30));

        let err = first_rx.try_recv().unwrap().unwrap().unwrap_err();
        assert!(err.contains("timed out"), "unexpected error: {err}");

        // Late callback from the timed-out generation must be ignored.
        backend.complete_auth(Ok(true));
        drain_events(&mut worker, &rx);
        assert_eq!(backend.pending_adds_len(), 0);

        let (second_tx, mut second_rx) = oneshot::channel();
        worker.handle_show(note("t2", "Retry"), second_tx);
        backend.complete_settings(AuthorizationStatus::Authorized);
        drain_events(&mut worker, &rx);
        backend.complete_add(Ok(()));
        drain_events(&mut worker, &rx);
        assert_eq!(second_rx.try_recv().unwrap(), Some(Ok(())));
    }

    #[test]
    fn add_notification_error_is_returned_to_caller() {
        let (backend, _tx, rx, mut worker) = make_worker(WorkerTimeouts::default());
        let (done_tx, mut done_rx) = oneshot::channel();
        worker.handle_show(note("t1", "Hello"), done_tx);

        backend.complete_settings(AuthorizationStatus::Authorized);
        drain_events(&mut worker, &rx);
        backend.complete_add(Err("Delivery failed (domain=UNErrorDomain, code=42)".into()));
        drain_events(&mut worker, &rx);

        let err = done_rx.try_recv().unwrap().unwrap().unwrap_err();
        assert!(err.contains("code=42"), "unexpected error: {err}");
    }
}
