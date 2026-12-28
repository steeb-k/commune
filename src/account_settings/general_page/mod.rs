use adw::{prelude::*, subclass::prelude::*};
use commune_core::updates::{Channel, current_version};
use gettextrs::gettext;
use gtk::{gio, glib, glib::clone};
use ruma::{
    OwnedMxcUri,
    api::client::discovery::get_authorization_server_metadata::v1::{
        AccountManagementActionData, AuthorizationServerMetadata,
    },
};
use tracing::error;

mod change_password_subpage;
mod deactivate_account_subpage;
mod log_out_subpage;
mod third_party_ids_subpage;

pub use self::{
    change_password_subpage::ChangePasswordSubpage,
    deactivate_account_subpage::DeactivateAccountSubpage, log_out_subpage::LogOutSubpage,
    third_party_ids_subpage::ThirdPartyIdsSubpage,
};
use super::AccountSettings;
use crate::{
    Application,
    components::{ActionButton, ActionState, ButtonCountRow, CopyableRow, EditableAvatar},
    gettext_f,
    prelude::*,
    session::{
        IdentityServerChoice, Session, identity_server_choice,
        identity_server_choice_for_preference, set_identity_server_preference,
    },
    spawn, spawn_tokio, toast,
    updates::{UpdateState, Updates},
    utils::{OngoingAsyncAction, TemplateCallbacks, klipy, media::FileInfo},
};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/org/gnome/Fractal/ui/account_settings/general_page/mod.ui")]
    #[properties(wrapper_type = super::GeneralPage)]
    pub struct GeneralPage {
        #[template_child]
        avatar: TemplateChild<EditableAvatar>,
        #[template_child]
        display_name: TemplateChild<adw::EntryRow>,
        #[template_child]
        display_name_button: TemplateChild<ActionButton>,
        #[template_child]
        user_id: TemplateChild<CopyableRow>,
        #[template_child]
        user_sessions_row: TemplateChild<ButtonCountRow>,
        #[template_child]
        change_password_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        third_party_ids_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        manage_account_row: TemplateChild<adw::ButtonRow>,
        #[template_child]
        homeserver: TemplateChild<CopyableRow>,
        #[template_child]
        session_id: TemplateChild<CopyableRow>,
        #[template_child]
        deactivate_account_button: TemplateChild<adw::ButtonRow>,
        #[template_child]
        gif_search_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        gif_search_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        dark_mode_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        chat_bubbles_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        url_previews_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        removed_messages_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        save_folder_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        save_folder_reset_button: TemplateChild<gtk::Button>,
        #[template_child]
        save_new_media_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        search_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        search_backfill_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        search_depth_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        storage_row: TemplateChild<adw::ExpanderRow>,
        #[template_child]
        storage_media_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_media_kinds_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_events_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_search_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_state_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_crypto_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        storage_other_row: TemplateChild<adw::ActionRow>,
        /// Whether a measurement or a cleanup of the storage is running.
        storage_busy: Cell<bool>,
        #[template_child]
        save_jobs: TemplateChild<crate::components::MediaSaveJobs>,
        #[template_child]
        share_presence_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        identity_server_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        updates_group: TemplateChild<adw::PreferencesGroup>,
        #[template_child]
        updates_automatic_row: TemplateChild<adw::SwitchRow>,
        #[template_child]
        updates_channel_row: TemplateChild<adw::ComboRow>,
        #[template_child]
        updates_status_row: TemplateChild<adw::ActionRow>,
        #[template_child]
        updates_notes_button: TemplateChild<gtk::Button>,
        #[template_child]
        updates_action_button: TemplateChild<gtk::Button>,
        /// Set while the channel row is being written to, so that the change
        /// it emits is not read back as the user choosing a channel.
        updates_channel_guard: Cell<bool>,
        /// The application's updater, which these rows are a view of.
        updates: OnceCell<Updates>,
        /// The current session.
        #[property(get, set = Self::set_session, nullable)]
        session: glib::WeakRef<Session>,
        /// The ancestor [`AccountSettings`].
        #[property(get, set = Self::set_account_settings, nullable)]
        account_settings: glib::WeakRef<AccountSettings>,
        capabilities_data: RefCell<CapabilitiesData>,
        changing_avatar: RefCell<Option<OngoingAsyncAction<OwnedMxcUri>>>,
        changing_display_name: RefCell<Option<OngoingAsyncAction<String>>>,
        avatar_uri_handler: RefCell<Option<glib::SignalHandlerId>>,
        display_name_handler: RefCell<Option<glib::SignalHandlerId>>,
        user_sessions_count_handler: RefCell<Option<glib::SignalHandlerId>>,
        /// The binding of the "Removed Messages" row to the session's
        /// settings.
        removed_messages_binding: RefCell<Option<glib::Binding>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GeneralPage {
        const NAME: &'static str = "AccountSettingsGeneralPage";
        type Type = super::GeneralPage;
        type ParentType = adw::PreferencesPage;

        fn class_init(klass: &mut Self::Class) {
            crate::components::MediaSaveJobs::ensure_type();

            Self::bind_template(klass);
            Self::bind_template_callbacks(klass);
            TemplateCallbacks::bind_template_callbacks(klass);
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GeneralPage {
        fn constructed(&self) {
            self.parent_constructed();

            // The setting is the source of truth: `Application` watches the
            // same key and is what actually tells libadwaita about it, so this
            // row does not have to know that the style manager exists.
            Application::default()
                .settings()
                .bind("force-dark-mode", &*self.dark_mode_row, "active")
                .build();

            Application::default()
                .settings()
                .bind("chat-bubbles-enabled", &*self.chat_bubbles_row, "active")
                .build();

            Application::default()
                .settings()
                .bind("url-previews-enabled", &*self.url_previews_row, "active")
                .build();

            Application::default()
                .settings()
                .bind("share-presence", &*self.share_presence_row, "active")
                .build();

            self.set_up_updates();

            // There is nothing to turn on when this build has no API key.
            if klipy::is_available() {
                self.gif_search_group.set_visible(true);

                Application::default()
                    .settings()
                    .bind("gif-search-enabled", &*self.gif_search_row, "active")
                    .build();
            }
        }
    }

    impl WidgetImpl for GeneralPage {}
    impl PreferencesPageImpl for GeneralPage {}

    #[gtk::template_callbacks]
    impl GeneralPage {
        /// Show where saved media goes.
        fn update_save_folder(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let saver = session.core().media_saver();

            self.save_folder_row
                .set_subtitle(&saver.folder().display().to_string());
            self.save_folder_reset_button
                .set_visible(saver.has_chosen_folder());
        }

        /// Choose the folder saved media goes to.
        #[template_callback]
        async fn choose_save_folder(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let saver = session.core().media_saver().clone();

            let dialog = gtk::FileDialog::builder()
                .title(gettext("Save Media To…"))
                .modal(true)
                .accept_label(gettext("Choose"))
                .initial_folder(&gtk::gio::File::for_path(saver.folder()))
                .build();

            let parent_window = self.obj().root().and_downcast::<gtk::Window>();
            // An error here is the dialog being dismissed.
            let Ok(folder) = dialog.select_folder_future(parent_window.as_ref()).await else {
                return;
            };
            // A folder that is not on this machine's file system has no
            // path, and there is nowhere to write then.
            let Some(path) = folder.path() else {
                toast!(self.obj(), gettext("That folder cannot be saved to"));
                return;
            };

            saver.set_folder(Some(path));
            self.update_save_folder();
        }

        /// Go back to saving media to the downloads folder.
        #[template_callback]
        fn reset_save_folder(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            session.core().media_saver().set_folder(None);
            self.update_save_folder();
        }

        /// Keep whether new media is saved in every room.
        #[template_callback]
        fn save_new_media_changed(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            session
                .core()
                .media_saver()
                .set_auto_all(self.save_new_media_row.is_active());
        }

        /// Measure the storage the first time its row is opened, and
        /// again each time after: `doc/storage.md`. Not before, because
        /// measuring reads every message kept on the device.
        #[template_callback]
        async fn storage_expanded(&self) {
            if self.storage_row.is_expanded() {
                self.measure_storage().await;
            }
        }

        /// Measure the storage and write it into the rows.
        async fn measure_storage(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            if self.storage_busy.replace(true) {
                return;
            }
            self.storage_row.set_subtitle(&gettext("Measuring…"));

            let usage = session.core().storage_usage().await;
            self.storage_busy.set(false);

            let size = |bytes: Option<u64>| {
                bytes.map_or_else(
                    || gettext("Unknown"),
                    |bytes| glib::format_size(bytes).into(),
                )
            };
            self.storage_row
                .set_subtitle(&glib::format_size(usage.total_bytes));
            self.storage_media_row
                .set_subtitle(&size(usage.media_store_bytes));
            self.storage_events_row
                .set_subtitle(&size(usage.event_cache_bytes));
            self.storage_search_row
                .set_subtitle(&size(usage.search_index_bytes));
            self.storage_search_row
                .set_visible(usage.search_index_bytes.is_some());
            self.storage_state_row
                .set_subtitle(&size(usage.state_store_bytes));
            self.storage_crypto_row
                .set_subtitle(&size(usage.crypto_store_bytes));

            let known = [
                usage.media_store_bytes,
                usage.event_cache_bytes,
                usage.search_index_bytes,
                usage.state_store_bytes,
                usage.crypto_store_bytes,
            ]
            .into_iter()
            .flatten()
            .sum::<u64>();
            self.storage_other_row
                .set_subtitle(&glib::format_size(usage.total_bytes.saturating_sub(known)));

            let kind = |name: String, usage: commune_core::session::MediaKindUsage| {
                gettext_f(
                    // Translators: Do NOT translate the content between '{' and '}',
                    // these are variable names. One line of a list, such as
                    // "Pictures: 12, of which 3.4 MB are cached".
                    "{kind}: {count}, {size} cached",
                    &[
                        ("kind", &name),
                        ("count", &usage.count.to_string()),
                        ("size", &glib::format_size(usage.bytes)),
                    ],
                )
            };
            self.storage_media_kinds_row.set_subtitle(
                &[
                    kind(gettext("Pictures"), usage.images),
                    kind(gettext("Videos"), usage.videos),
                    kind(gettext("Audio"), usage.audio),
                    kind(gettext("Files"), usage.files),
                ]
                .join("\n"),
            );
        }

        /// Empty the media cache, after asking.
        #[template_callback]
        async fn clear_media_cache(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            if self.storage_busy.get() {
                return;
            }

            let dialog = adw::AlertDialog::builder()
                .default_response("cancel")
                .heading(gettext("Clear the Cached Media?"))
                .body(gettext(
                    "Pictures, videos and files that were fetched are removed from this device. Nothing is lost: each is fetched from the homeserver again when you next look at it.",
                ))
                .build();
            dialog.add_responses(&[("cancel", &gettext("Cancel")), ("clear", &gettext("Clear"))]);
            dialog.set_response_appearance("clear", adw::ResponseAppearance::Destructive);

            let obj = self.obj();
            if dialog.choose_future(Some(&*obj)).await != "clear" {
                return;
            }

            self.storage_busy.set(true);
            self.storage_row.set_subtitle(&gettext("Clearing…"));
            let result = session.core().clear_media_cache().await;
            self.storage_busy.set(false);

            if let Err(error) = result {
                error!("Could not clear the media cache: {error}");
                toast!(obj, gettext("Could not clear the cached media"));
            }
            self.measure_storage().await;
        }

        /// Keep whether the search index is filled in the background.
        #[template_callback]
        fn search_backfill_changed(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            session
                .core()
                .search_backfill()
                .set_enabled(self.search_backfill_row.is_active());
        }

        /// Keep how far back the search index is filled. The rows of the
        /// list are `BACKFILL_DEPTHS`, in its order.
        #[template_callback]
        fn search_depth_changed(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };
            let Some(weeks) = usize::try_from(self.search_depth_row.selected())
                .ok()
                .and_then(|row| commune_core::session::BACKFILL_DEPTHS.get(row))
            else {
                return;
            };
            session.core().search_backfill().set_depth_weeks(*weeks);
        }

        /// Bind the Updates group to the application's updater.
        ///
        /// The whole group is present whatever the platform: a Flatpak has a
        /// perfectly good answer to "how do I get the next version", and
        /// hiding the question would only make somebody go looking for it.
        /// What changes is that the controls are insensitive and the row says
        /// where updates actually come from.
        fn set_up_updates(&self) {
            let updates = self
                .updates
                .get_or_init(|| Application::default().updates())
                .clone();

            // The running version, not the one on offer: it does not change
            // for the life of the process, so it is written once here rather
            // than in `update_updates_row()`, which runs again every time the
            // updater's state moves.
            self.updates_status_row.set_title(&gettext_f(
                // Translators: Do NOT translate the content between '{' and '}', these are
                // variable names. `{build}` is the build number, which orders two builds of
                // the same version.
                "Version {version} (build {build})",
                &[
                    ("version", current_version()),
                    ("build", &commune_core::config::build_number().to_string()),
                ],
            ));

            if !updates.supported() {
                self.updates_automatic_row.set_visible(false);
                self.updates_action_button.set_visible(false);
                self.updates_status_row.set_subtitle(&updates.status());
                return;
            }

            self.updates_automatic_row
                .set_active(updates.check_automatically());
            self.updates_automatic_row.connect_active_notify(clone!(
                #[weak]
                updates,
                move |row| {
                    updates.set_check_automatically(row.is_active());
                }
            ));

            self.set_up_updates_channel(&updates);

            // The status sentence and the button label are two views of one
            // state, so they are written together whenever it moves.
            updates.connect_state_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |updates| {
                    imp.update_updates_row(updates);
                }
            ));
            updates.connect_status_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |updates| {
                    imp.update_updates_row(updates);
                }
            ));

            self.update_updates_row(&updates);
        }

        /// Fill the channel row, and hide it when there is no choice to make.
        fn set_up_updates_channel(&self, updates: &Updates) {
            let channels = Channel::available_for_profile();

            if channels.len() < 2 {
                return;
            }

            let names = channels
                .iter()
                .map(|channel| match channel {
                    Channel::Stable => gettext("Stable"),
                    Channel::Rc => gettext("Release Candidates"),
                    Channel::Nightly => gettext("Nightly"),
                })
                .collect::<Vec<_>>();
            let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());

            self.updates_channel_row.set_model(Some(&model));
            self.updates_channel_row.set_visible(true);

            let selected = channels
                .iter()
                .position(|channel| *channel == updates.channel())
                .unwrap_or_default();

            self.updates_channel_guard.set(true);
            self.updates_channel_row
                .set_selected(u32::try_from(selected).unwrap_or_default());
            self.updates_channel_guard.set(false);

            self.updates_channel_row.connect_selected_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                #[weak]
                updates,
                move |row| {
                    // Setting the row above emits this too, and acting on
                    // that would turn showing the page into choosing a
                    // channel.
                    if imp.updates_channel_guard.get() {
                        return;
                    }

                    if let Some(channel) =
                        Channel::available_for_profile().get(row.selected() as usize)
                    {
                        updates.set_channel(*channel);
                    }
                }
            ));
        }

        /// Write the status row and its button for the updater's state.
        fn update_updates_row(&self, updates: &Updates) {
            self.updates_status_row.set_subtitle(&updates.status());

            let (label, sensitive) = match updates.state() {
                UpdateState::Available => (gettext("Update"), true),
                UpdateState::Checking => (gettext("Checking…"), false),
                UpdateState::Downloading | UpdateState::Installing => (gettext("Updating…"), false),
                UpdateState::Idle | UpdateState::UpToDate | UpdateState::Failed => {
                    (gettext("Check Now"), true)
                }
            };

            self.updates_action_button.set_label(&label);
            self.updates_action_button.set_sensitive(sensitive);
            self.updates_notes_button
                .set_visible(updates.state() == UpdateState::Available);
        }

        /// Check for an update, or install the one that was found.
        #[template_callback]
        fn activate_update_action(&self) {
            let Some(updates) = self.updates.get() else {
                return;
            };

            if updates.state() == UpdateState::Available {
                updates.install();
            } else {
                updates.check(true);
            }
        }

        /// Open the release notes of the update that was found.
        #[template_callback]
        fn open_release_notes(&self) {
            let Some(url) = self.updates.get().and_then(Updates::release_notes_url) else {
                return;
            };

            gtk::UriLauncher::new(&url).launch(
                Application::default().main_window().as_ref(),
                gio::Cancellable::NONE,
                |result| {
                    if let Err(error) = result {
                        error!("Could not open the release notes: {error}");
                    }
                },
            );
        }

        /// Set the current session.
        fn set_session(&self, session: Option<Session>) {
            let prev_session = self.session.upgrade();
            if prev_session == session {
                return;
            }

            if let Some(session) = prev_session {
                let user = session.user();

                if let Some(handler) = self.avatar_uri_handler.take() {
                    user.avatar_data()
                        .image()
                        .expect("user of session always has an avatar image")
                        .disconnect(handler);
                }
                if let Some(handler) = self.display_name_handler.take() {
                    user.disconnect(handler);
                }
                if let Some(handler) = self.user_sessions_count_handler.take() {
                    session.user_sessions().other_sessions().disconnect(handler);
                }
            }

            if let Some(binding) = self.removed_messages_binding.take() {
                binding.unbind();
            }

            self.session.set(session.as_ref());
            self.obj().notify_session();

            let Some(session) = session else {
                return;
            };

            // The account's own setting, unlike the rows beside it: it is
            // kept with the session and not with the application.
            let removed_messages_binding = session
                .settings()
                .bind_property(
                    "show-removed-messages",
                    &*self.removed_messages_row,
                    "active",
                )
                .bidirectional()
                .sync_create()
                .build();
            self.removed_messages_binding
                .replace(Some(removed_messages_binding));

            self.user_id.set_subtitle(session.user_id().as_str());

            // The saving of media: the folder, the switch, and the saves of
            // whole rooms that are under way.
            self.save_new_media_row
                .set_active(session.core().media_saver().auto_all());
            self.save_jobs.set_session(&session, None);
            // Where the index does not outlive the run there is nothing to
            // fill, and no switch.
            self.search_group
                .set_visible(commune_core::session::SearchBackfill::is_supported());
            self.search_backfill_row
                .set_active(session.core().search_backfill().is_enabled());
            // A depth that is not in the list, from a file written by
            // hand, shows as the default and is left alone until changed.
            let depth_weeks = session.core().search_backfill().depth_weeks();
            let depth_row = commune_core::session::BACKFILL_DEPTHS
                .iter()
                .position(|weeks| *weeks == depth_weeks)
                .or_else(|| {
                    commune_core::session::BACKFILL_DEPTHS
                        .iter()
                        .position(|weeks| *weeks == commune_core::session::BACKFILL_WEEKS)
                })
                .and_then(|row| u32::try_from(row).ok())
                .unwrap_or_default();
            self.search_depth_row.set_selected(depth_row);
            self.update_save_folder();
            self.homeserver.set_subtitle(session.homeserver().as_str());
            self.session_id.set_subtitle(session.session_id());

            let user = session.user();
            let avatar_uri_handler = user
                .avatar_data()
                .image()
                .expect("user of session always has an avatar image")
                .connect_uri_string_notify(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |avatar_image| {
                        imp.user_avatar_changed(avatar_image.uri().as_ref());
                    }
                ));
            self.avatar_uri_handler.replace(Some(avatar_uri_handler));

            let display_name_handler = user.connect_display_name_notify(clone!(
                #[weak(rename_to=imp)]
                self,
                move |user| {
                    imp.user_display_name_changed(&user.display_name());
                }
            ));
            self.display_name_handler
                .replace(Some(display_name_handler));

            let other_user_sessions = session.user_sessions().other_sessions();
            let user_sessions_count_handler = other_user_sessions.connect_items_changed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |other_user_sessions, _, _, _| {
                    imp.user_sessions_row
                        .set_count((other_user_sessions.n_items() + 1).to_string());
                }
            ));
            self.user_sessions_row
                .set_count((other_user_sessions.n_items() + 1).to_string());
            self.user_sessions_count_handler
                .replace(Some(user_sessions_count_handler));

            spawn!(
                glib::Priority::LOW,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    async move {
                        imp.load_capabilities().await;
                    }
                )
            );

            spawn!(
                glib::Priority::LOW,
                clone!(
                    #[weak(rename_to = imp)]
                    self,
                    async move {
                        imp.update_identity_server_row().await;
                    }
                )
            );
        }

        /// Say which identity server would be used, and on whose word.
        async fn update_identity_server_row(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let choice = identity_server_choice(&session).await;
            self.set_identity_server_subtitle(choice);
        }

        /// Write the identity server row's subtitle for the given choice.
        fn set_identity_server_subtitle(&self, choice: IdentityServerChoice) {
            let subtitle = match choice {
                IdentityServerChoice::Account(base_url) => gettext_f(
                    // Translators: Do NOT translate the content between '{' and '}', this is a
                    // variable name.
                    "{server}, set on this account",
                    &[("server", &base_url)],
                ),
                IdentityServerChoice::Declined => gettext("None, by choice on this account"),
                IdentityServerChoice::Homeserver(base_url) => gettext_f(
                    // Translators: Do NOT translate the content between '{' and '}', this is a
                    // variable name.
                    "{server}, suggested by the homeserver",
                    &[("server", &base_url)],
                ),
                IdentityServerChoice::None => gettext("None"),
            };
            self.identity_server_row.set_subtitle(&subtitle);
        }

        /// Ask which identity server to use.
        #[template_callback]
        async fn edit_identity_server(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let dialog = adw::AlertDialog::builder()
                .heading(gettext("Identity Server"))
                .body(gettext(
                    "An identity server is only used to invite somebody by email address. Leave the field empty to use none at all.",
                ))
                .build();

            let entry = gtk::Entry::builder()
                .placeholder_text("https://…")
                .activates_default(true)
                .build();
            if let IdentityServerChoice::Account(base_url) = identity_server_choice(&session).await
            {
                entry.set_text(&base_url);
            }
            dialog.set_extra_child(Some(&entry));

            dialog.add_responses(&[
                ("cancel", &gettext("Cancel")),
                ("default", &gettext("Use the Homeserver’s")),
                ("save", &gettext("Save")),
            ]);
            dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("save"));
            dialog.set_close_response("cancel");

            let preference = match dialog.choose_future(Some(&*self.obj())).await.as_str() {
                "save" => {
                    let text = entry.text();
                    let text = text.trim();
                    if text.is_empty() {
                        // An empty field is a choice: no identity server.
                        ruma::JsOption::Null
                    } else {
                        ruma::JsOption::Some(text.to_owned())
                    }
                }
                "default" => ruma::JsOption::Undefined,
                _ => return,
            };

            match set_identity_server_preference(&session, preference.clone()).await {
                Ok(()) => {
                    // The SDK's cached account data lags this write until the
                    // next sync, so the row is told what was written instead
                    // of asking the cache and reading yesterday's answer.
                    let choice = identity_server_choice_for_preference(&session, preference).await;
                    self.set_identity_server_subtitle(choice);
                }
                Err(crate::session::IdentityServerError::NoServer) => {
                    toast!(
                        self.obj(),
                        gettext("That server does not answer as an identity server")
                    );
                }
                Err(crate::session::IdentityServerError::Other) => {
                    toast!(
                        self.obj(),
                        gettext("Could not save the identity server preference")
                    );
                }
            }
        }

        /// Set the ancestor [`AccountSettings`].
        fn set_account_settings(&self, account_settings: Option<&AccountSettings>) {
            self.account_settings.set(account_settings);

            if let Some(account_settings) = account_settings {
                account_settings.connect_oauth_server_metadata_changed(clone!(
                    #[weak(rename_to = imp)]
                    self,
                    move |_| {
                        imp.update_capabilities();
                    }
                ));
            }

            self.update_capabilities();
        }

        /// The OAuth 2.0 authorization server metadata, if any.
        fn oauth_server_metadata(&self) -> Option<AuthorizationServerMetadata> {
            self.account_settings
                .upgrade()
                .and_then(|s| s.oauth_server_metadata())
        }

        /// Load the possible changes on the user account.
        async fn load_capabilities(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let client = session.client();
            let handle = spawn_tokio!(async move {
                let capabilities = client.homeserver_capabilities();
                tokio::try_join!(
                    capabilities.can_change_avatar(),
                    capabilities.can_change_displayname(),
                    capabilities.can_change_password(),
                )
            });

            let capabilities = match handle.await.expect("task was not aborted") {
                Ok((can_change_avatar, can_change_displayname, can_change_password)) => {
                    CapabilitiesData {
                        can_change_avatar,
                        can_change_displayname,
                        can_change_password,
                    }
                }
                Err(error) => {
                    error!("Could not fetch capabilities: {error}");
                    CapabilitiesData::default()
                }
            };

            self.capabilities_data.replace(capabilities);
            self.update_capabilities();
        }

        /// Update the possible changes on the user account with the current
        /// state.
        fn update_capabilities(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let uses_oauth_api = session.uses_oauth_api();
            let has_account_management_url = self
                .oauth_server_metadata()
                .is_some_and(|metadata| metadata.account_management_uri.is_some());
            let capabilities_data = self.capabilities_data.borrow();

            self.avatar
                .set_editable(capabilities_data.can_change_avatar);
            self.display_name
                .set_editable(capabilities_data.can_change_displayname);
            self.change_password_row
                .set_visible(!has_account_management_url && capabilities_data.can_change_password);
            // On a homeserver whose account management is in the browser, the
            // identifiers are managed there — the same page the row below
            // opens.
            self.third_party_ids_row
                .set_visible(!has_account_management_url);
            self.manage_account_row
                .set_visible(has_account_management_url);
            self.deactivate_account_button
                .set_visible(!uses_oauth_api || has_account_management_url);
        }

        /// Open the URL to manage the account.
        #[template_callback]
        async fn manage_account(&self) {
            let Some(metadata) = self.oauth_server_metadata() else {
                error!("Could not find OAuth 2.0 authorization server metadata");
                return;
            };

            let Some(url) =
                metadata.account_management_url_with_action(AccountManagementActionData::Profile)
            else {
                error!("Could not build OAuth 2.0 account management URL");
                return;
            };

            if let Err(error) = gtk::UriLauncher::new(url.as_str())
                .launch_future(self.obj().root().and_downcast_ref::<gtk::Window>())
                .await
            {
                error!("Could not launch OAuth 2.0 account management URL: {error}");
            }
        }

        /// Update the view when the user's avatar changed.
        fn user_avatar_changed(&self, uri: Option<&OwnedMxcUri>) {
            if let Some(action) = self.changing_avatar.borrow().as_ref() {
                if uri != action.as_value() {
                    // This is not the change we expected, maybe another device did a change too.
                    // Let's wait for another change.
                    return;
                }
            } else {
                // No action is ongoing, we don't need to do anything.
                return;
            }

            // Reset the state.
            self.changing_avatar.take();
            self.avatar.success();

            let obj = self.obj();
            if uri.is_none() {
                toast!(obj, gettext("Avatar removed successfully"));
            } else {
                toast!(obj, gettext("Avatar changed successfully"));
            }
        }

        /// Change the avatar of the user with the one in the given file.
        #[template_callback]
        async fn change_avatar(&self, file: gio::File) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let avatar = &self.avatar;
            avatar.edit_in_progress();

            let info = match FileInfo::try_from_file(&file).await {
                Ok(info) => info,
                Err(error) => {
                    error!("Could not load user avatar file info: {error}");
                    toast!(self.obj(), gettext("Could not load file"));
                    avatar.reset();
                    return;
                }
            };

            let data = match file.load_contents_future().await {
                Ok((data, _)) => data,
                Err(error) => {
                    error!("Could not load user avatar file: {error}");
                    toast!(self.obj(), gettext("Could not load file"));
                    avatar.reset();
                    return;
                }
            };

            let client = session.client();
            let client_clone = client.clone();
            let handle = spawn_tokio!(async move {
                client_clone
                    .media()
                    .upload(&info.mime, data.into(), None)
                    .await
            });

            let uri = match handle.await.expect("task was not aborted") {
                Ok(res) => res.content_uri,
                Err(error) => {
                    error!("Could not upload user avatar: {error}");
                    toast!(self.obj(), gettext("Could not upload avatar"));
                    avatar.reset();
                    return;
                }
            };

            let (action, weak_action) = OngoingAsyncAction::set(uri.clone());
            self.changing_avatar.replace(Some(action));

            let uri_clone = uri.clone();
            let handle =
                spawn_tokio!(
                    async move { client.account().set_avatar_url(Some(&uri_clone)).await }
                );

            match handle.await.expect("task was not aborted") {
                Ok(()) => {
                    // If the user is in no rooms, we won't receive the update via sync, so change
                    // the avatar manually if this request succeeds before the avatar is updated.
                    // Because this action can finish in user_avatar_changed, we must only act if
                    // this is still the current action.
                    if weak_action.is_ongoing() {
                        session.user().set_avatar_url(Some(uri));
                    }
                }
                Err(error) => {
                    // Because this action can finish in user_avatar_changed, we must only act if
                    // this is still the current action.
                    if weak_action.is_ongoing() {
                        self.changing_avatar.take();
                        error!("Could not change user avatar: {error}");
                        toast!(self.obj(), gettext("Could not change avatar"));
                        avatar.reset();
                    }
                }
            }
        }

        /// Remove the current avatar of the user.
        #[template_callback]
        async fn remove_avatar(&self) {
            let Some(session) = self.session.upgrade() else {
                return;
            };

            // Ask for confirmation.
            let confirm_dialog = adw::AlertDialog::builder()
                .default_response("cancel")
                .heading(gettext("Remove Avatar?"))
                .body(gettext("Do you really want to remove your avatar?"))
                .build();
            confirm_dialog.add_responses(&[
                ("cancel", &gettext("Cancel")),
                ("remove", &gettext("Remove")),
            ]);
            confirm_dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);

            let obj = self.obj();
            if confirm_dialog.choose_future(Some(&*obj)).await != "remove" {
                return;
            }

            let avatar = &*self.avatar;
            avatar.removal_in_progress();

            let (action, weak_action) = OngoingAsyncAction::remove();
            self.changing_avatar.replace(Some(action));

            let client = session.client();
            let handle = spawn_tokio!(async move { client.account().set_avatar_url(None).await });

            match handle.await.expect("task was not aborted") {
                Ok(()) => {
                    // If the user is in no rooms, we won't receive the update via sync, so change
                    // the avatar manually if this request succeeds before the avatar is updated.
                    // Because this action can finish in avatar_changed, we must only act if this is
                    // still the current action.
                    if weak_action.is_ongoing() {
                        session.user().set_avatar_url(None);
                    }
                }
                Err(error) => {
                    // Because this action can finish in avatar_changed, we must only act if this is
                    // still the current action.
                    if weak_action.is_ongoing() {
                        self.changing_avatar.take();
                        error!("Could not remove user avatar: {error}");
                        toast!(obj, gettext("Could not remove avatar"));
                        avatar.reset();
                    }
                }
            }
        }

        /// Update the view when the text of the display name changed.
        #[template_callback]
        fn display_name_changed(&self) {
            self.display_name_button
                .set_visible(self.has_display_name_changed());
        }

        /// Whether the display name in the entry row is different than the
        /// user's.
        fn has_display_name_changed(&self) -> bool {
            let Some(session) = self.session.upgrade() else {
                return false;
            };
            let text = self.display_name.text();
            let display_name = session.user().display_name();

            text != display_name
        }

        /// Update the view when the user's display name changed.
        fn user_display_name_changed(&self, name: &str) {
            if let Some(action) = self.changing_display_name.borrow().as_ref() {
                if action.as_value().map(String::as_str) == Some(name) {
                    // This is not the change we expected, maybe another device did a change too.
                    // Let's wait for another change.
                    return;
                }
            } else {
                // No action is ongoing, we don't need to do anything.
                return;
            }

            // Reset state.
            self.changing_display_name.take();

            let entry = &self.display_name;
            let button = &self.display_name_button;

            entry.remove_css_class("error");
            entry.set_sensitive(true);
            button.set_visible(false);
            button.set_state(ActionState::Confirm);
            toast!(self.obj(), gettext("Name changed successfully"));
        }

        /// Change the display name of the user.
        #[template_callback]
        async fn change_display_name(&self) {
            if !self.has_display_name_changed() {
                // Nothing to do.
                return;
            }
            let Some(session) = self.session.upgrade() else {
                return;
            };

            let entry = &self.display_name;
            let button = &self.display_name_button;

            entry.set_sensitive(false);
            button.set_state(ActionState::Loading);

            let display_name = entry.text().trim().to_string();

            let (action, weak_action) = OngoingAsyncAction::set(display_name.clone());
            self.changing_display_name.replace(Some(action));

            let client = session.client();
            let display_name_clone = display_name.clone();
            let handle = spawn_tokio!(async move {
                client
                    .account()
                    .set_display_name(Some(&display_name_clone))
                    .await
            });

            match handle.await.expect("task was not aborted") {
                Ok(()) => {
                    // If the user is in no rooms, we won't receive the update via sync, so change
                    // the avatar manually if this request succeeds before the avatar is updated.
                    // Because this action can finish in user_display_name_changed, we must only act
                    // if this is still the current action.
                    if weak_action.is_ongoing() {
                        session.user().set_name(Some(display_name));
                    }
                }
                Err(error) => {
                    // Because this action can finish in user_display_name_changed, we must only act
                    // if this is still the current action.
                    if weak_action.is_ongoing() {
                        self.changing_display_name.take();
                        error!("Could not change user display name: {error}");
                        toast!(self.obj(), gettext("Could not change display name"));
                        button.set_state(ActionState::Retry);
                        entry.add_css_class("error");
                        entry.set_sensitive(true);
                    }
                }
            }
        }
    }
}

glib::wrapper! {
    /// Account settings page about the user and the session.
    pub struct GeneralPage(ObjectSubclass<imp::GeneralPage>)
        @extends gtk::Widget, adw::PreferencesPage,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GeneralPage {
    pub fn new(session: &Session) -> Self {
        glib::Object::builder().property("session", session).build()
    }
}

/// The data necessary to compute the capabilities of the server.
#[derive(Debug, Default, Clone)]
struct CapabilitiesData {
    /// Whether changing the user's avatar is allowed by the homeserver.
    can_change_avatar: bool,
    /// Whether changing the user's display name is allowed by the homeserver.
    can_change_displayname: bool,
    /// Whether changing the user's password is allowed by the homeserver.
    can_change_password: bool,
}
