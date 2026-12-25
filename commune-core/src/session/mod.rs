//! A Matrix user session, headless.
//!
//! This is the application's `session/mod.rs` with the `GObject` shell and the
//! GTK main loop removed. Three things changed shape and everything else is
//! the same logic in the same order:
//!
//! * **Change propagation.** `GObject` properties with `notify` became
//!   [`eyeball::SharedObservable`]s — the same primitive the SDK itself uses —
//!   so state, offline-ness, reachability and the user profile are subscribable
//!   streams.
//! * **No UI-thread hop.** The application bounced every sync response and
//!   session change through `glib::MainContext`. Here the handlers run directly
//!   on the tokio task that received the value; whoever subscribes decides
//!   where to consume the streams.
//! * **Reachability.** `gio::NetworkMonitor` became a plain TCP dial to the
//!   homeserver plus [`Session::network_changed()`], which the embedder calls
//!   whenever the platform reports a connectivity change (GTK from
//!   `NetworkMonitor`, Android from `ConnectivityManager`).
//!
//! The subsystems the application hangs off its session — verification,
//! notifications, presence, image packs, account data, calls — arrive with
//! their own extraction chunks. The room list is here: `prepare()` loads it
//! and feeds it the sync loop's room updates.
//!
//! Every async method here must run inside the core's tokio runtime (the
//! sync loop sleeps and dials sockets). `SessionList` already does; the FFI
//! facade will wrap calls in `RUNTIME.spawn`.

mod account;
mod calls;
mod create_room;
mod directory;
mod global_account_data;
mod ignored_users;
mod image_packs;
mod notifications;
mod presence;
mod remote;
mod room;
mod room_list;
mod scheduled;
mod search_backfill;
mod security;
mod sidebar;
mod storage;
mod user_sessions;
mod verification;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use eyeball::{SharedObservable, Subscriber};
use futures_util::{
    StreamExt,
    future::{BoxFuture, select_ok},
};
use matrix_sdk::{
    Client, SessionChange,
    config::SyncSettings,
    media::MediaRetentionPolicy,
    sync::{RoomUpdates, SyncResponse},
};
use ruma::{
    OwnedDeviceId, OwnedMxcUri, OwnedUserId,
    api::client::{
        filter::{FilterDefinition, RoomFilter},
        profile::{AvatarUrl, DisplayName},
        search::search_events::v3::UserProfile,
    },
    assign,
};
use tokio::{
    net::TcpStream,
    sync::{broadcast, mpsc},
    task::AbortHandle,
    time::sleep,
};
use tokio_stream::wrappers::BroadcastStream;
use tracing::{debug, error, info};
use url::Url;

// The facade's create-then-add flow is the only reader; see the function.
#[cfg(feature = "ffi")]
pub(crate) use self::image_packs::room_state_packs_including_empty;
pub use self::{
    account::{
        AccountManagementError, PendingEmail, ThirdPartyId, ThirdPartyIds, ThirdPartyMedium,
    },
    calls::{
        Call, CallEndReason, CallError, CallEvent, CallOutcome, CallState, Calls, INVITE_LIFETIME,
        IceServers, NEGOTIATE_LIFETIME, RawTurnCredentials, TurnCredentials, TurnServer, can_call,
        first_stream_id, load_turn_credentials, other_member, sdp_has_video,
    },
    create_room::{CreateRoomError, CreateRoomOptions, CreateRoomVisibility},
    directory::{DirectoryError, PublicRoomsPage, PublicRoomsQuery},
    global_account_data::{
        AccountDataError, DEFAULT_INVITE_AVATARS_ENABLED, DEFAULT_MEDIA_PREVIEWS,
        GlobalAccountData, QUICK_REACTIONS_LEN,
    },
    ignored_users::{IgnoredUsers, IgnoredUsersError},
    image_packs::{
        ImagePack, ImagePackSource, ImagePacks, ImagePacksError, RoomPackKind, UnavailablePack,
        room_state_packs, sticker_content,
    },
    notifications::{
        NotificationBody, NotificationsError, NotificationsGlobalSetting, NotificationsRoomSetting,
        NotificationsSettings, NotificationsSpecialRule, NotifiedEvent, PushError,
        PushedFetchError, PushedNotification, fetch_pushed_event, notified_event,
    },
    presence::{Presence, PresenceError, PresenceList, UserPresence},
    remote::{
        PROFILE_VALIDITY_DURATION, PeekedMessage, ROOM_DATA_VALIDITY_DURATION, RemoteCache,
        RemoteRoom, RemoteRoomEntry, RemoteRoomError, RemoteRoomState, RemoteUserEntry,
        RemoteUserError, RemoteUserProfile, RemoteUserState, RoomPeekError, SpaceChild,
        SpaceChildren, SpaceChildrenError, UrlPreview, UrlPreviewEntry, UrlPreviewError,
        UrlPreviewImage, UrlPreviewState, UrlPreviewSupport, url_host,
    },
    room::{
        AclProblem, AliasError, AliasesState, ComposerChunk, ContentPreview, DuplicateGuard,
        EditRevision, EditRevisionContent, HistoryVisibilityValue, JoinRule, JoinRuleState,
        JoinRuleValue, LatestMessage, MAX_BATCH_SIZE, MAX_POLL_ANSWERS, MIN_POLL_ANSWERS,
        MediaHistoryError, MediaHistoryEvent, MediaHistoryKind, MediaHistoryPage, MediaMeasure,
        Member, MemberList, MemberRole, Membership, NewPoll, POWER_LEVEL_MAX, Permissions,
        PermissionsError, PermissionsState, Poll, PollAnswer, PollDefinition, PollError, PollForm,
        PollKind, PollVote, PowerLevelsMatrix, ReceiptPosition, RefusedAction, RefusedSend, Room,
        RoomAliases, RoomCategory, RoomDetailsError, RoomDisplayName, RoomHighlight, RoomSearch,
        RoomSettingsError, SearchError, SearchResult, SendFailureReason, ServerAclError,
        ServerNotice, StablePollContent, StablePollEvent, StablePolls, TargetRoomCategory,
        ThreadCountMap, ThreadCounts, ThreadList, ThreadListError, Timeline, TimelineError,
        TimelineFocusKind, UpgradeInfo, acls_are_equal, add_room_to_space, aggregate_stable_polls,
        caption_content, check_acl, check_upload_size, cmp_room_versions, compose_message,
        compute_join_rule, emoticon_plain, media_history, parent_spaces, poll_preview,
        poll_question, polls_in_timelines, remove_room_from_space, set_polls_in_timelines,
        superseded_positions, tally, toggle_poll_selection, unrestricted_acl,
    },
    room_list::{DirectChatError, JoinError, RoomList, RoomMetainfo},
    scheduled::{
        MAX_SCHEDULE_DAYS, ScheduleError, ScheduledMessage, cancel_scheduled, schedule_message,
        scheduled_messages, scheduling_supported, send_scheduled_now,
    },
    search_backfill::{
        BACKFILL_DEPTHS, BACKFILL_EVERYTHING, BACKFILL_WEEKS, MAX_WALK_EVENTS, RoomCoverage,
        SearchBackfill, SearchBackfillRun, SearchBackfillState, SearchBackfillStatus,
    },
    security::{
        BootstrapError, CryptoIdentityState, RecoveryError, RecoveryOutcome, RecoveryState,
        RoomKeysError, SessionSecurity, SessionVerificationState,
    },
    sidebar::{SIDEBAR_ITEMS, SidebarIconItemKind, SidebarItemKind, SidebarSectionName},
    storage::{MediaKindUsage, StorageError, StorageUsage, empty_media_cache, measure_storage},
    user_sessions::{Device, DeviceError, UserSessions},
    verification::{
        DEFAULT_SUPPORTED_METHODS, IdentityVerification, VerificationError, VerificationKey,
        VerificationList, VerificationState,
    },
};
use crate::{
    RUNTIME,
    matrix::{self, ClientSetupError},
    secret::StoredSession,
    settings::{SessionListSettings, SessionSettings},
    spawn_tokio,
    utils::TokioDrop,
};

/// The database key for persisting the session's profile.
const SESSION_PROFILE_KEY: &str = "session_profile";
/// The number of consecutive missed synchronizations before the session is
/// marked as offline.
///
/// Note that this is set to `2`, but the count begins at `0` so this would
/// match the third missed synchronization.
const MISSED_SYNC_OFFLINE_COUNT: usize = 2;
/// The delays in seconds to wait for when a sync fails, depending on the number
/// of missed attempts.
const MISSED_SYNC_DELAYS: &[u64] = &[1, 5, 10, 20, 30];
/// How long a reachability probe waits before calling the homeserver
/// unreachable.
const REACHABILITY_TIMEOUT: Duration = Duration::from_secs(10);
/// How long to wait before probing reachability again after a failure.
const REACHABILITY_RETRY_DELAY: Duration = Duration::from_secs(10);

/// The state of the session.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SessionState {
    LoggedOut,
    #[default]
    Init,
    InitialSync,
    Ready,
}

/// The profile of the session's own user.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SessionProfile {
    /// The display name of the user, if any.
    pub display_name: Option<String>,
    /// The avatar of the user, if any.
    pub avatar_url: Option<OwnedMxcUri>,
}

/// What can go wrong while changing the account's own profile.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    /// The file could not be read.
    #[error("the image could not be read")]
    UnreadableImage,
    /// The homeserver refused.
    ///
    /// Boxed because `matrix_sdk::Error` is large enough that carrying it
    /// by value makes every `Result` here expensive.
    #[error(transparent)]
    Server(#[from] Box<matrix_sdk::Error>),
}

impl crate::UserFacingError for AccountError {
    fn to_user_facing(&self) -> String {
        match self {
            Self::UnreadableImage => "Could not read the image.".to_owned(),
            // The embedder renders an SDK error itself — the GTK
            // application's rendering is translated — so this is the
            // fallback the Kotlin side gets.
            Self::Server(error) => error.to_string(),
        }
    }
}

/// What can go wrong while logging out.
#[derive(Debug, thiserror::Error)]
pub enum LogoutError {
    /// The homeserver would not end the session.
    ///
    /// Boxed because `matrix_sdk::Error` is large enough that carrying it
    /// by value makes every `Result` here expensive.
    #[error("could not log the session out")]
    Server(#[from] Box<matrix_sdk::Error>),
}

impl crate::UserFacingError for LogoutError {
    fn to_user_facing(&self) -> String {
        // The application renders this with `gettext`; this is the Kotlin
        // side's fallback.
        "Could not log the session out".to_owned()
    }
}

/// A Matrix user session.
///
/// Cheap to clone; every clone shares the same state.
#[derive(Debug, Clone)]
pub struct Session {
    inner: Arc<SessionInner>,
}

/// A weak reference to a [`Session`].
///
/// What everything owned by the session holds, so that dropping the session
/// actually drops it.
#[derive(Debug, Clone)]
pub struct WeakSession(std::sync::Weak<SessionInner>);

impl WeakSession {
    /// A reference to no session at all.
    pub(crate) fn dead() -> Self {
        Self(std::sync::Weak::new())
    }

    /// The session, if it is still alive.
    #[must_use]
    pub fn upgrade(&self) -> Option<Session> {
        self.0.upgrade().map(|inner| Session { inner })
    }
}

#[derive(Debug)]
struct SessionInner {
    /// The stored session this was restored from.
    info: StoredSession,
    /// The current settings for this session.
    settings: SessionSettings,
    /// The Matrix client for this session.
    client: TokioDrop<Client>,
    /// The current state of the session.
    state: SharedObservable<SessionState>,
    /// Whether this session has a connection to the homeserver.
    is_homeserver_reachable: SharedObservable<bool>,
    /// Whether this session is synchronized with the homeserver.
    is_offline: SharedObservable<bool>,
    /// The profile of the session's own user.
    profile: SharedObservable<SessionProfile>,
    /// The number of missed synchronizations in a row.
    ///
    /// Capped at `MISSED_SYNC_DELAYS.len() - 1`.
    missed_sync_count: AtomicUsize,
    /// The running sync loop.
    sync_handle: Mutex<Option<AbortHandle>>,
    /// The task watching session changes.
    session_changes_handle: Mutex<Option<AbortHandle>>,
    /// The pending retry of the reachability probe.
    reachability_retry_handle: Mutex<Option<AbortHandle>>,
    /// Guard so only one reachability check runs at a time.
    reachability_lock: tokio::sync::Mutex<()>,
    /// Where the sync loop sends room updates for the room list to consume.
    room_updates_tx: mpsc::UnboundedSender<RoomUpdates>,
    /// The receiving end, until the room list takes it.
    room_updates_rx: Mutex<Option<mpsc::UnboundedReceiver<RoomUpdates>>>,
    /// The room list of this session.
    room_list: std::sync::OnceLock<RoomList>,
    /// The users this account ignores.
    ignored_users: std::sync::OnceLock<IgnoredUsers>,
    /// The settings in the global account data, built on first use.
    global_account_data: std::sync::OnceLock<GlobalAccountData>,
    /// What the homeserver said about who is around, built on first use.
    presence_list: std::sync::OnceLock<PresenceList>,
    /// Remote rooms, users and URL previews, asked for once and kept for a
    /// while; built on first use.
    remote_cache: std::sync::OnceLock<RemoteCache>,
    /// The notifications settings of the account, built on first use.
    notifications_settings: std::sync::OnceLock<NotificationsSettings>,
    /// The image packs available to this account, built on first use.
    image_packs: std::sync::OnceLock<ImagePacks>,
    /// The saving of media to a folder, built on first use.
    media_saver: std::sync::OnceLock<crate::media_save::MediaSaver>,
    /// The filling of the search index, built on first use.
    search_backfill: std::sync::OnceLock<SearchBackfill>,
    /// The account's other sessions.
    user_sessions: std::sync::OnceLock<UserSessions>,
    /// The security of this session, built on first use.
    security: std::sync::OnceLock<SessionSecurity>,
    /// The ongoing identity verifications, built on first use.
    verification_list: std::sync::OnceLock<VerificationList>,
    /// The calls of this session, built on first use.
    calls: std::sync::OnceLock<Calls>,
    /// Where the rooms report what was refused and undone.
    refused_sends: broadcast::Sender<RefusedSend>,
    /// The task feeding the room list from the sync loop.
    room_updates_handle: Mutex<Option<AbortHandle>>,
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        for slot in [
            &mut self.sync_handle,
            &mut self.session_changes_handle,
            &mut self.reachability_retry_handle,
            &mut self.room_updates_handle,
        ] {
            if let Ok(Some(handle)) = slot.get_mut().map(Option::take) {
                handle.abort();
            }
        }
    }
}

impl Session {
    /// Construct an existing session.
    pub async fn new(
        stored_session: StoredSession,
        settings: SessionSettings,
    ) -> Result<Self, ClientSetupError> {
        let tokens = stored_session
            .load_tokens()
            .await
            .ok_or(ClientSetupError::NoSessionTokens)?;

        let stored_session_clone = stored_session.clone();
        let client = spawn_tokio!(async move {
            let client = matrix::client_with_stored_session(stored_session_clone, tokens).await?;

            // Make sure that we use the proper retention policy.
            let media = client.media();
            let used_media_retention_policy = media.media_retention_policy().await?;
            let wanted_media_retention_policy = MediaRetentionPolicy::default();

            if used_media_retention_policy != wanted_media_retention_policy {
                media
                    .set_media_retention_policy(wanted_media_retention_policy)
                    .await?;
            }

            Ok::<_, ClientSetupError>(client)
        })
        .await
        .expect("task was not aborted")?;

        let (room_updates_tx, room_updates_rx) = mpsc::unbounded_channel();

        let inner = Arc::new(SessionInner {
            info: stored_session,
            settings,
            client: TokioDrop::new(client),
            state: SharedObservable::new(SessionState::default()),
            is_homeserver_reachable: SharedObservable::new(false),
            is_offline: SharedObservable::new(false),
            profile: SharedObservable::new(SessionProfile::default()),
            missed_sync_count: AtomicUsize::new(0),
            sync_handle: Mutex::new(None),
            session_changes_handle: Mutex::new(None),
            reachability_retry_handle: Mutex::new(None),
            reachability_lock: tokio::sync::Mutex::new(()),
            room_updates_tx,
            room_updates_rx: Mutex::new(Some(room_updates_rx)),
            room_list: std::sync::OnceLock::new(),
            ignored_users: std::sync::OnceLock::new(),
            global_account_data: std::sync::OnceLock::new(),
            presence_list: std::sync::OnceLock::new(),
            remote_cache: std::sync::OnceLock::new(),
            notifications_settings: std::sync::OnceLock::new(),
            image_packs: std::sync::OnceLock::new(),
            media_saver: std::sync::OnceLock::new(),
            search_backfill: std::sync::OnceLock::new(),
            user_sessions: std::sync::OnceLock::new(),
            security: std::sync::OnceLock::new(),
            verification_list: std::sync::OnceLock::new(),
            calls: std::sync::OnceLock::new(),
            refused_sends: broadcast::channel(16).0,
            room_updates_handle: Mutex::new(None),
        });

        Ok(Self { inner })
    }

    /// Create a new session from the session of the given Matrix client.
    pub async fn create(
        client: &Client,
        list_settings: &SessionListSettings,
    ) -> Result<Self, ClientSetupError> {
        let stored_session = StoredSession::new(client).await?;
        let settings = list_settings.get_or_create(&stored_session.id);

        Self::new(stored_session, settings).await
    }

    /// Finish initialization of this session.
    pub async fn prepare(&self) {
        let inner = &self.inner;

        {
            let weak = Arc::downgrade(inner);
            RUNTIME.spawn(async move {
                let Some(inner) = weak.upgrade() else { return };
                // First, load the profile from the cache, it will be quicker.
                inner.init_user_profile().await;
                // Then, check if the profile changed.
                inner.update_user_profile().await;
            });
        }

        SessionInner::watch_session_changes(inner);
        SessionInner::update_homeserver_reachable(inner).await;

        self.room_list().load().await;
        self.consume_room_updates();
        self.ignored_users().load().await;

        // Verification, security, calls, the account data and presence
        // attach here, as the application's session does when it is ready.
        let _ = self.verification_list();
        let _ = self.global_account_data();
        self.presence_list().watch();
        // The push rules need the client, which exists now.
        notifications::spawn_load(self.notifications_settings());
        let _ = self.security();
        self.calls().init();

        let client = self.client();
        spawn_tokio!(async move {
            client
                .send_queue()
                .respawn_tasks_for_rooms_with_unsent_requests()
                .await;
        });

        inner.set_state(SessionState::InitialSync);
        SessionInner::sync(inner);

        debug!(session = self.session_id(), "A new session was prepared");
    }

    /// Subscribe to the reactions, edits and the like that were refused for
    /// good and undone, which nothing else on screen tells.
    #[must_use]
    pub fn subscribe_refused_sends(&self) -> broadcast::Receiver<RefusedSend> {
        self.inner.refused_sends.subscribe()
    }

    /// Report a request that was refused and undone.
    pub(crate) fn report_refused_send(&self, refused: RefusedSend) {
        // Fails when nobody listens, which is fine.
        let _ = self.inner.refused_sends.send(refused);
    }

    /// The stored session this was restored from.
    #[must_use]
    pub fn info(&self) -> &StoredSession {
        &self.inner.info
    }

    /// The local session's ID.
    #[must_use]
    pub fn session_id(&self) -> &str {
        &self.inner.info.id
    }

    /// The Matrix session's user ID.
    #[must_use]
    pub fn user_id(&self) -> &OwnedUserId {
        &self.inner.info.user_id
    }

    /// The Matrix session's homeserver.
    #[must_use]
    pub fn homeserver(&self) -> &Url {
        &self.inner.info.homeserver
    }

    /// The Matrix session's device ID.
    #[must_use]
    pub fn device_id(&self) -> &OwnedDeviceId {
        &self.inner.info.device_id
    }

    /// Whether this session uses the OAuth 2.0 API.
    #[must_use]
    pub fn uses_oauth_api(&self) -> bool {
        self.inner.info.client_id.is_some()
    }

    /// The current settings for this session.
    #[must_use]
    pub fn settings(&self) -> &SessionSettings {
        &self.inner.settings
    }

    /// The Matrix client.
    #[must_use]
    pub fn client(&self) -> Client {
        (*self.inner.client).clone()
    }

    /// The current state of the session.
    #[must_use]
    pub fn state(&self) -> SessionState {
        self.inner.state.get()
    }

    /// Subscribe to the state of the session.
    pub fn subscribe_state(&self) -> Subscriber<SessionState> {
        self.inner.state.subscribe()
    }

    /// Whether this session is synchronized with the homeserver.
    #[must_use]
    pub fn is_offline(&self) -> bool {
        self.inner.is_offline.get()
    }

    /// Subscribe to whether this session is synchronized with the
    /// homeserver.
    pub fn subscribe_is_offline(&self) -> Subscriber<bool> {
        self.inner.is_offline.subscribe()
    }

    /// Whether this session has a connection to the homeserver.
    #[must_use]
    pub fn is_homeserver_reachable(&self) -> bool {
        self.inner.is_homeserver_reachable.get()
    }

    /// Subscribe to whether this session has a connection to the
    /// homeserver.
    pub fn subscribe_is_homeserver_reachable(&self) -> Subscriber<bool> {
        self.inner.is_homeserver_reachable.subscribe()
    }

    /// The profile of the session's own user.
    #[must_use]
    pub fn profile(&self) -> SessionProfile {
        self.inner.profile.get()
    }

    /// Subscribe to the profile of the session's own user.
    pub fn subscribe_profile(&self) -> Subscriber<SessionProfile> {
        self.inner.profile.subscribe()
    }

    /// Re-read the account's profile from the homeserver.
    ///
    /// Refreshes the observable and the on-disk cache, which is what
    /// `prepare()` does once at startup and nothing did again.
    pub async fn refresh_profile(&self) {
        self.inner.update_user_profile().await;
    }

    /// Change the account's display name.
    ///
    /// The observable is updated here as well as by the sync that follows,
    /// for the reason the application's general page gives: an account in
    /// no rooms is never told about its own profile change, so this is the
    /// only copy that would ever be corrected.
    pub async fn set_display_name(&self, name: &str) -> Result<(), AccountError> {
        let client = self.client();
        let name = name.to_owned();
        let stored = name.clone();

        spawn_tokio!(async move { client.account().set_display_name(Some(&name)).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| AccountError::Server(Box::new(error)))?;

        let mut profile = self.inner.profile.get();
        profile.display_name = Some(stored);
        self.inner.profile.set_if_not_eq(profile);

        Ok(())
    }

    /// Upload the given image and make it the account's avatar.
    ///
    /// Split into an upload and a set of the avatar URL exactly as the
    /// application splits it, because the URI the upload returns is what
    /// the local profile has to be corrected with.
    pub async fn set_avatar(&self, mime: &mime::Mime, data: Vec<u8>) -> Result<(), AccountError> {
        let client = self.client();
        let mime = mime.clone();

        let uri = spawn_tokio!(async move { client.media().upload(&mime, data, None).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| AccountError::Server(Box::new(error)))?
            .content_uri;

        let client = self.client();
        let stored = uri.clone();
        spawn_tokio!(async move { client.account().set_avatar_url(Some(&uri)).await })
            .await
            .expect("task was not aborted")
            .map_err(|error| AccountError::Server(Box::new(error)))?;

        let mut profile = self.inner.profile.get();
        profile.avatar_url = Some(stored);
        self.inner.profile.set_if_not_eq(profile);

        Ok(())
    }

    /// A weak reference to this session.
    #[must_use]
    pub fn downgrade(&self) -> WeakSession {
        WeakSession(Arc::downgrade(&self.inner))
    }

    /// The room list of this session.
    #[must_use]
    pub fn room_list(&self) -> &RoomList {
        self.inner
            .room_list
            .get_or_init(|| RoomList::new(self.downgrade()))
    }

    /// The users this account ignores.
    #[must_use]
    pub fn ignored_users(&self) -> &IgnoredUsers {
        self.inner
            .ignored_users
            .get_or_init(|| IgnoredUsers::new(self.downgrade()))
    }

    /// The settings in the global account data of this account.
    ///
    /// Built on first use, and from `prepare()`; reading the account data
    /// starts then, and the SDK's streams keep it fresh.
    #[must_use]
    pub fn global_account_data(&self) -> &GlobalAccountData {
        self.inner.global_account_data.get_or_init(|| {
            let account_data = GlobalAccountData::new(self.downgrade());
            global_account_data::spawn_load(&account_data);
            account_data
        })
    }

    /// What the homeserver has said about who is around.
    ///
    /// Built on first use, and watching sync from `prepare()`.
    #[must_use]
    pub fn presence_list(&self) -> &PresenceList {
        self.inner
            .presence_list
            .get_or_init(|| PresenceList::new(self.downgrade()))
    }

    /// The notifications settings of this account.
    ///
    /// Built on first use; read from the push rules once the session is
    /// ready, which is what `prepare()` does.
    #[must_use]
    pub fn notifications_settings(&self) -> &NotificationsSettings {
        self.inner
            .notifications_settings
            .get_or_init(|| NotificationsSettings::new(self.downgrade()))
    }

    /// Remote rooms, users and URL previews, asked for once and kept for a
    /// while.
    #[must_use]
    pub fn remote_cache(&self) -> &RemoteCache {
        self.inner
            .remote_cache
            .get_or_init(|| RemoteCache::new(self.downgrade()))
    }

    /// The image packs available to this account.
    ///
    /// Built on first use, as the application builds its `ImagePacks`
    /// when the session is first asked for them; loading the enabled
    /// packs starts then, and the SDK's event handlers keep them fresh.
    #[must_use]
    pub fn image_packs(&self) -> &ImagePacks {
        self.inner.image_packs.get_or_init(|| {
            let packs = ImagePacks::new(self.downgrade());
            image_packs::spawn_load(&packs);
            packs
        })
    }

    /// The saving of this session's media to a folder: the folder, the
    /// saves of whole rooms and the saving of new media as it arrives.
    ///
    /// Built on first use, which is also what carries on a save the last
    /// run was closed over and starts looking for new media — so the
    /// embedder asks for it once the session is ready, not only when a
    /// window that shows it opens. This has no counterpart in the
    /// application's own session; see `doc/media-saving.md`.
    #[must_use]
    pub fn media_saver(&self) -> &crate::media_save::MediaSaver {
        self.inner.media_saver.get_or_init(|| {
            let dir = crate::paths::DataType::Persistent
                .dir_path()
                .join("media-save")
                .join(self.session_id());
            let saver = crate::media_save::MediaSaver::new(
                self.client(),
                dir,
                crate::media_save::default_folder(),
            );
            saver.start();
            crate::media_save::spawn_sweeps(&saver, self.downgrade());
            saver
        })
    }

    /// The filling of the search index with history this device never
    /// loaded: three months of every encrypted room, paged back in the
    /// background.
    ///
    /// Built on first use, which is also what starts it — so the embedder
    /// asks for it once the session is ready, as it does for
    /// [`Self::media_saver`]. This has no counterpart in the application's
    /// own session; see `doc/search.md`.
    #[must_use]
    pub fn search_backfill(&self) -> &SearchBackfill {
        self.inner.search_backfill.get_or_init(|| {
            let backfill = SearchBackfill::new(
                self.client(),
                crate::matrix::search_backfill_dir(
                    &self.inner.info.data_path(),
                    &self.inner.info.cache_path(),
                ),
            );
            backfill.start();
            backfill
        })
    }

    /// The security of this session: its crypto identity, its verification
    /// and account recovery.
    ///
    /// Built on first use, and from `prepare()`; the SDK's streams keep it
    /// current from then on.
    #[must_use]
    pub fn security(&self) -> &SessionSecurity {
        self.inner.security.get_or_init(|| {
            let security = SessionSecurity::new(self.downgrade());
            security::spawn_load(&security);
            security
        })
    }

    /// The ongoing identity verifications, following incoming requests.
    ///
    /// Built on first use, and from `prepare()`, as the application
    /// initializes its list when the session is ready.
    #[must_use]
    pub fn verification_list(&self) -> &VerificationList {
        self.inner.verification_list.get_or_init(|| {
            let list = VerificationList::new(self.downgrade());
            verification::spawn_init(&list);
            list
        })
    }

    /// The calls of this session.
    ///
    /// Built on first use; `prepare()` installs its handlers.
    #[must_use]
    pub fn calls(&self) -> &Calls {
        self.inner
            .calls
            .get_or_init(|| Calls::new(self.downgrade()))
    }

    /// The account's other sessions.
    ///
    /// Not loaded by `prepare()`: the list costs two requests and only the
    /// account settings ever look at it, so it loads on first use.
    #[must_use]
    pub fn user_sessions(&self) -> &UserSessions {
        self.inner
            .user_sessions
            .get_or_init(|| UserSessions::new(self.downgrade()))
    }

    /// Feed the room list from the sync loop's room updates.
    fn consume_room_updates(&self) {
        let Some(mut receiver) = self
            .inner
            .room_updates_rx
            .lock()
            .expect("mutex is not poisoned")
            .take()
        else {
            return;
        };

        let weak = self.downgrade();
        let handle = RUNTIME
            .spawn(async move {
                while let Some(updates) = receiver.recv().await {
                    let Some(session) = weak.upgrade() else {
                        break;
                    };
                    session.room_list().handle_room_updates(updates);
                }
            })
            .abort_handle();

        *self
            .inner
            .room_updates_handle
            .lock()
            .expect("mutex is not poisoned") = Some(handle);
    }

    /// Tell the session that the platform's network connectivity changed.
    ///
    /// The embedder calls this from whatever its platform offers —
    /// `NetworkMonitor` on GTK, `ConnectivityManager` on Android — and the
    /// session finds out what that means for the homeserver by probing it.
    pub fn network_changed(&self) {
        let weak = Arc::downgrade(&self.inner);
        RUNTIME.spawn(async move {
            if let Some(inner) = weak.upgrade() {
                SessionInner::update_homeserver_reachable(&inner).await;
            }
        });
    }

    /// Drop any stale offline claim and find out fresh.
    ///
    /// For the moment the application comes back to the foreground, when what
    /// this session last learned about its connection predates a background
    /// freeze. See the application's `session/mod.rs` for the full story.
    pub fn recheck_connectivity(&self) {
        let inner = &self.inner;

        if inner.state.get() < SessionState::InitialSync {
            return;
        }

        let was_struggling =
            inner.is_offline.get() || inner.missed_sync_count.load(Ordering::Relaxed) > 0;
        inner.missed_sync_count.store(0, Ordering::Relaxed);
        inner.set_offline(false);

        if !was_struggling {
            // The sync loop is healthy — its running long-poll is already
            // the fresh check.
            return;
        }

        if inner.is_homeserver_reachable.get() {
            // Restart the sync loop rather than let it sleep out a backoff
            // delay measured against a network that no longer exists.
            inner.abort_sync();
            SessionInner::sync(inner);
        } else {
            // The reachability check restarts the sync loop itself when it
            // succeeds.
            self.network_changed();
        }
    }

    /// Tell the session whether the homeserver can be reached, from an
    /// instrument better than the session's own probe.
    ///
    /// The session dials the homeserver's port when the network changes;
    /// an embedder with `gio::NetworkMonitor` knows about captive portals,
    /// metered links and proxies the dial does not, and reports here
    /// instead. A pending re-probe is dropped, and the sync loop restarts
    /// or stops as the answer says.
    pub fn report_homeserver_reachable(&self, is_reachable: bool) {
        let inner = &self.inner;

        if let Some(handle) = inner
            .reachability_retry_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }

        SessionInner::set_is_homeserver_reachable(inner, is_reachable);
    }

    /// Log out of this session.
    pub async fn log_out(&self) -> Result<(), LogoutError> {
        debug!(
            session = self.session_id(),
            "The session is about to be logged out"
        );

        // The Android pusher removal returns with the push chunk; it has to
        // go before the access token that can remove it does.

        let client = self.client();
        let handle = spawn_tokio!(async move { client.logout().await });

        match handle.await.expect("task was not aborted") {
            Ok(()) => {
                self.inner.clean_up().await;
                Ok(())
            }
            Err(logout_error) => {
                error!(
                    session = self.session_id(),
                    "Could not log the session out: {logout_error}"
                );
                Err(Box::new(logout_error).into())
            }
        }
    }

    /// Clean up this session after it was logged out.
    ///
    /// This should only be called if the session has been logged out without
    /// calling [`Session::log_out()`].
    pub async fn clean_up(&self) {
        self.inner.clean_up().await;
    }
}

impl SessionInner {
    /// Set the current state of the session.
    fn set_state(&self, state: SessionState) {
        let old_state = self.state.get();

        if old_state == SessionState::LoggedOut || old_state == state {
            // The session should be dismissed when it has been logged out, so
            // we do not accept anymore state changes.
            return;
        }

        self.state.set(state);
    }

    /// Abort the running sync loop, if any.
    fn abort_sync(&self) {
        if let Some(handle) = self
            .sync_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }
    }

    /// Whether the homeserver answers a TCP dial.
    ///
    /// Every address the name resolves to is dialled at once and the first
    /// to answer wins. A dial to one address at a time, the way
    /// `TcpStream::connect` takes a name, spends the whole timeout on an
    /// address that swallows the SYN before it tries the next — which is
    /// what `localhost` does on Windows, where `::1` hangs and `127.0.0.1`
    /// answers at once — and called a reachable homeserver unreachable.
    async fn probe_homeserver(&self) -> bool {
        let homeserver = &self.info.homeserver;

        let Some(host) = homeserver.host_str() else {
            error!(
                session = self.info.id,
                "Homeserver URL has no host to probe"
            );
            return false;
        };
        let port = homeserver.port_or_known_default().unwrap_or(443);

        let probe = async {
            let addrs = tokio::net::lookup_host((host, port)).await?;
            let dials = addrs
                .map(|addr| Box::pin(TcpStream::connect(addr)))
                .collect::<Vec<_>>();
            if dials.is_empty() {
                return Err(std::io::Error::other("the name resolves to no address"));
            }
            select_ok(dials).await.map(|(stream, _)| stream)
        };

        match tokio::time::timeout(REACHABILITY_TIMEOUT, probe).await {
            Ok(Ok(_)) => true,
            Ok(Err(connect_error)) => {
                error!(
                    session = self.info.id,
                    "Homeserver is not reachable: {connect_error}"
                );
                false
            }
            Err(_) => {
                error!(
                    session = self.info.id,
                    "Homeserver is not reachable: probe timed out"
                );
                false
            }
        }
    }

    /// Check whether the homeserver is reachable.
    async fn update_homeserver_reachable(self: &Arc<Self>) {
        // If there is a retry pending, cancel it, we will add a new one later
        // if needed.
        if let Some(handle) = self
            .reachability_retry_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }

        let Ok(_guard) = self.reachability_lock.try_lock() else {
            // There is an ongoing check.
            return;
        };

        let is_homeserver_reachable = self.probe_homeserver().await;

        self.set_is_homeserver_reachable(is_homeserver_reachable);

        if !is_homeserver_reachable {
            // Check again later if the homeserver is reachable.
            let weak = Arc::downgrade(self);
            let handle = RUNTIME
                .spawn(async move {
                    sleep(REACHABILITY_RETRY_DELAY).await;
                    if let Some(inner) = weak.upgrade() {
                        // This retry is the pending one. The check begins by
                        // cancelling the pending retry, and cancelling a task
                        // from inside itself ends it at its next await — the
                        // probe — with no answer and no further retry, which
                        // left a session whose first probe failed offline for
                        // good. The application's `glib` timeout had already
                        // fired when it was removed, so it never had this.
                        inner
                            .reachability_retry_handle
                            .lock()
                            .expect("mutex is not poisoned")
                            .take();
                        update_homeserver_reachable_boxed(inner).await;
                    }
                })
                .abort_handle();
            *self
                .reachability_retry_handle
                .lock()
                .expect("mutex is not poisoned") = Some(handle);
        }
    }

    /// Set whether the homeserver is reachable.
    fn set_is_homeserver_reachable(self: &Arc<Self>, is_reachable: bool) {
        if self.is_homeserver_reachable.get() == is_reachable {
            return;
        }

        self.is_homeserver_reachable.set(is_reachable);
        self.abort_sync();

        if is_reachable {
            info!(session = self.info.id, "Homeserver is reachable");

            // Restart the sync loop.
            Self::sync(self);
        } else {
            self.set_offline(true);
        }
    }

    /// Set whether this session is synchronized with the homeserver.
    fn set_offline(&self, is_offline: bool) {
        if self.is_offline.get() == is_offline {
            return;
        }

        if !is_offline {
            // Restart the send queues, in case they were stopped.
            let client = (*self.client).clone();
            spawn_tokio!(async move {
                client.send_queue().set_enabled(true).await;
            });
        }

        self.is_offline.set(is_offline);
    }

    /// Watch the changes of the session, like being logged out or the
    /// tokens being refreshed.
    fn watch_session_changes(self: &Arc<Self>) {
        let receiver = self.client.subscribe_to_session_changes();
        let weak = Arc::downgrade(self);

        let handle = RUNTIME
            .spawn(async move {
                let mut stream = BroadcastStream::new(receiver);

                while let Some(change) = stream.next().await {
                    let Ok(change) = change else {
                        continue;
                    };
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };

                    match change {
                        SessionChange::UnknownToken { .. } => {
                            info!(
                                session = inner.info.id,
                                "The access token is invalid, cleaning up the session…"
                            );
                            inner.clean_up().await;
                        }
                        SessionChange::TokensRefreshed => {
                            inner.store_tokens().await;
                        }
                    }
                }
            })
            .abort_handle();

        *self
            .session_changes_handle
            .lock()
            .expect("mutex is not poisoned") = Some(handle);
    }

    /// Start syncing the Matrix client.
    fn sync(self: &Arc<Self>) {
        if self.state.get() < SessionState::InitialSync || !self.is_homeserver_reachable.get() {
            return;
        }

        let client = (*self.client).clone();
        let weak = Arc::downgrade(self);

        let handle = RUNTIME
            .spawn(async move {
                // The event cache needs no subscription since matrix-sdk 0.20: it
                // is always enabled, and is handed the room updates by the sync
                // response flow itself.

                // TODO: only create the filter once and reuse it in the future
                let filter = assign!(FilterDefinition::default(), {
                    room: assign!(RoomFilter::with_lazy_loading(), {
                        include_leave: true,
                    }),
                });

                let sync_settings = SyncSettings::new()
                    .timeout(Duration::from_secs(30))
                    .ignore_timeout_on_first_sync(true)
                    .filter(filter.into());

                let mut sync_stream = Box::pin(client.sync_stream(sync_settings).await);
                while let Some(response) = sync_stream.next().await {
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    let delay = inner.handle_sync_response(response);
                    drop(inner);

                    if let Some(delay) = delay {
                        sleep(delay).await;
                    }
                }
            })
            .abort_handle();

        *self.sync_handle.lock().expect("mutex is not poisoned") = Some(handle);
    }

    /// Handle the response received via sync.
    ///
    /// Returns the delay to wait for before making the next sync, if
    /// necessary.
    fn handle_sync_response(
        &self,
        response: Result<SyncResponse, matrix_sdk::Error>,
    ) -> Option<Duration> {
        debug!(session = self.info.id, "Received sync response");

        match response {
            Ok(response) => {
                // Buffered until the room list takes the receiving end; a
                // dropped receiver is fine too.
                let _ = self.room_updates_tx.send(response.rooms);

                if self.state.get() < SessionState::Ready {
                    self.set_state(SessionState::Ready);
                    // The notification handler and the Android pusher
                    // registration attach here with their chunks.
                }

                self.set_offline(false);
                self.missed_sync_count.store(0, Ordering::Relaxed);

                None
            }
            Err(sync_error) => {
                let missed_sync_count = self.missed_sync_count.load(Ordering::Relaxed);

                // If there are too many failed attempts, mark the session as offline.
                if missed_sync_count == MISSED_SYNC_OFFLINE_COUNT {
                    self.set_offline(true);
                }

                // Increase the count of missed syncs, if we have not reached the maximum value.
                if missed_sync_count < MISSED_SYNC_DELAYS.len() - 1 {
                    self.missed_sync_count
                        .store(missed_sync_count + 1, Ordering::Relaxed);
                }

                error!(
                    session = self.info.id,
                    "Could not perform sync: {sync_error}"
                );

                // Sleep a little between attempts.
                let delay = MISSED_SYNC_DELAYS[missed_sync_count];
                Some(Duration::from_secs(delay))
            }
        }
    }

    /// Load the cached profile of the user of this session.
    async fn init_user_profile(&self) {
        let profile = match self
            .client
            .state_store()
            .get_custom_value(SESSION_PROFILE_KEY.as_bytes())
            .await
        {
            Ok(Some(bytes)) => match serde_json::from_slice::<UserProfile>(&bytes) {
                Ok(profile) => profile,
                Err(deserialize_error) => {
                    error!(
                        session = self.info.id,
                        "Could not deserialize session profile: {deserialize_error}"
                    );
                    return;
                }
            },
            Ok(None) => return,
            Err(load_error) => {
                error!(
                    session = self.info.id,
                    "Could not load cached session profile: {load_error}"
                );
                return;
            }
        };

        self.profile.set_if_not_eq(SessionProfile {
            display_name: profile.displayname,
            avatar_url: profile.avatar_url,
        });
    }

    /// Update the profile of this session’s user.
    ///
    /// Fetches the updated profile and updates the local data.
    async fn update_user_profile(&self) {
        let profile = match self
            .client
            .account()
            .fetch_user_profile()
            .await
            .and_then(|response| {
                let mut profile = UserProfile::new();
                profile.displayname = response.get_static::<DisplayName>()?;
                profile.avatar_url = response.get_static::<AvatarUrl>()?;

                Ok(profile)
            }) {
            Ok(profile) => profile,
            Err(fetch_error) => {
                error!(
                    session = self.info.id,
                    "Could not fetch session profile: {fetch_error}"
                );
                return;
            }
        };

        let new_profile = SessionProfile {
            display_name: profile.displayname.clone(),
            avatar_url: profile.avatar_url.clone(),
        };

        if self.profile.get() == new_profile {
            // Nothing to update.
            return;
        }

        // Serialize first for caching to avoid a clone.
        let value = serde_json::to_vec(&profile);

        // Update the profile for the UI.
        self.profile.set(new_profile);

        // Update the cache.
        let value = match value {
            Ok(value) => value,
            Err(serialize_error) => {
                error!(
                    session = self.info.id,
                    "Could not serialize session profile: {serialize_error}"
                );
                return;
            }
        };

        if let Err(store_error) = self
            .client
            .state_store()
            .set_custom_value(SESSION_PROFILE_KEY.as_bytes(), value)
            .await
        {
            error!(
                session = self.info.id,
                "Could not cache session profile: {store_error}"
            );
        }
    }

    /// Update the stored session tokens.
    async fn store_tokens(&self) {
        let Some(session_tokens) = self.client.session_tokens() else {
            return;
        };

        debug!(session = self.info.id, "Storing updated session tokens…");
        self.info.store_tokens(session_tokens).await;
    }

    /// Clean up this session after it was logged out.
    ///
    /// This should only be called if the session has been logged out
    /// without calling `Session::log_out`.
    async fn clean_up(&self) {
        self.set_state(SessionState::LoggedOut);
        self.abort_sync();
        // A logged-out session has no homeserver left to reach; the retry
        // would otherwise go on probing every ten seconds for as long as the
        // process lives.
        if let Some(handle) = self
            .reachability_retry_handle
            .lock()
            .expect("mutex is not poisoned")
            .take()
        {
            handle.abort();
        }
        // Neither is there a history left to page back.
        if let Some(backfill) = self.search_backfill.get() {
            backfill.stop();
        }
        // The saves name rooms that are no longer there to be fetched.
        if let Some(saver) = self.media_saver.get() {
            saver.cancel_all();
        }
        self.settings.delete();
        self.info.clone().delete().await;

        // The notification withdrawal attaches here with its chunk.

        debug!(
            session = self.info.id,
            "The logged out session was cleaned up"
        );
    }
}

/// [`SessionInner::update_homeserver_reachable()`] behind a boxed future.
///
/// The retry task calls the function that scheduled it; without the box the
/// future type would contain itself.
fn update_homeserver_reachable_boxed(inner: Arc<SessionInner>) -> BoxFuture<'static, ()> {
    Box::pin(async move {
        SessionInner::update_homeserver_reachable(&inner).await;
    })
}
