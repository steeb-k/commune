#[cfg(not(target_os = "android"))]
use std::net::{Ipv4Addr, Ipv6Addr};

use adw::{prelude::*, subclass::prelude::*};
use gettextrs::gettext;
use gtk::{gio, glib, glib::clone};
use matrix_sdk::{
    Client,
    authentication::oauth::{
        ClientRegistrationData,
        registration::{ApplicationType, ClientMetadata, Localized, OAuthGrantType},
    },
};
use ruma::{
    OwnedServerName,
    api::client::{
        discovery::get_authorization_server_metadata::v1::Prompt,
        session::get_login_types::v3::LoginType,
    },
    serde::Raw,
};
use tracing::{error, info, warn};
use url::Url;

mod advanced_dialog;
mod greeter;
mod homeserver_page;
mod in_browser_page;
mod local_server;
mod method_page;
mod register_page;
mod reset_password_page;
mod session_setup_view;

/// Re-exported for `Application::process_uri`, which has to recognize the
/// redirect before it ever reaches this module.
#[cfg(target_os = "android")]
pub(crate) use self::local_server::ANDROID_REDIRECT_URI;
use self::{
    advanced_dialog::LoginAdvancedDialog,
    greeter::Greeter,
    homeserver_page::LoginHomeserverPage,
    in_browser_page::{LoginInBrowserData, LoginInBrowserPage},
    local_server::{RedirectHandle, spawn_local_server},
    method_page::LoginMethodPage,
    register_page::LoginRegisterPage,
    reset_password_page::LoginResetPasswordPage,
    session_setup_view::SessionSetupView,
};
// Android registers under a different client URI; see `client_metadata` below.
#[cfg(not(target_os = "android"))]
use crate::APP_HOMEPAGE_URL;
use crate::{
    APP_NAME, Application, RUNTIME, SETTINGS_KEY_CURRENT_SESSION, Window,
    components::OfflineBanner, prelude::*, secret::Secret, session::Session, spawn, spawn_tokio,
    toast,
};

/// A page of the login stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoginPage {
    /// The greeter page.
    Greeter,
    /// The homeserver page.
    Homeserver,
    /// The page to select a login method.
    Method,
    /// The page to create an account.
    Register,
    /// The page to set a new password after forgetting one.
    ResetPassword,
    /// The page to log in with the browser.
    InBrowser,
    /// The session setup stack.
    SessionSetup,
    /// The login is completed.
    Completed,
}

impl LoginPage {
    /// Get the tag for this page.
    const fn tag(self) -> &'static str {
        match self {
            Self::Greeter => Greeter::TAG,
            Self::Homeserver => LoginHomeserverPage::TAG,
            Self::Method => LoginMethodPage::TAG,
            Self::Register => LoginRegisterPage::TAG,
            Self::ResetPassword => LoginResetPasswordPage::TAG,
            Self::InBrowser => LoginInBrowserPage::TAG,
            Self::SessionSetup => SessionSetupView::TAG,
            Self::Completed => "completed",
        }
    }

    /// Get the page matching the given tag.
    ///
    /// Panics if the tag does not match any of the variants.
    fn from_tag(tag: &str) -> Self {
        match tag {
            Greeter::TAG => Self::Greeter,
            LoginHomeserverPage::TAG => Self::Homeserver,
            LoginMethodPage::TAG => Self::Method,
            LoginRegisterPage::TAG => Self::Register,
            LoginResetPasswordPage::TAG => Self::ResetPassword,
            LoginInBrowserPage::TAG => Self::InBrowser,
            SessionSetupView::TAG => Self::SessionSetup,
            "completed" => Self::Completed,
            _ => panic!("Unknown LoginPage: {tag}"),
        }
    }
}

/// What the login flow is being used for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum LoginPurpose {
    /// Logging into an account that exists.
    #[default]
    LogIn,
    /// Creating an account, then logging into it.
    CreateAccount,
}

mod imp {
    use std::cell::{Cell, RefCell};

    use glib::subclass::InitializingObject;

    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/org/gnome/Fractal/ui/login/mod.ui")]
    #[properties(wrapper_type = super::Login)]
    pub struct Login {
        #[template_child]
        navigation: TemplateChild<adw::NavigationView>,
        #[template_child]
        greeter: TemplateChild<Greeter>,
        #[template_child]
        homeserver_page: TemplateChild<LoginHomeserverPage>,
        #[template_child]
        method_page: TemplateChild<LoginMethodPage>,
        #[template_child]
        register_page: TemplateChild<LoginRegisterPage>,
        #[template_child]
        reset_password_page: TemplateChild<LoginResetPasswordPage>,
        #[template_child]
        in_browser_page: TemplateChild<LoginInBrowserPage>,
        #[template_child]
        done_button: TemplateChild<gtk::Button>,
        /// Whether auto-discovery is enabled.
        #[property(get, set = Self::set_autodiscovery, construct, explicit_notify, default = true)]
        autodiscovery: Cell<bool>,
        /// What this flow is being used for.
        purpose: Cell<LoginPurpose>,
        /// The Matrix client used to log in.
        client: RefCell<Option<Client>>,
        /// The session that was just logged in.
        session: RefCell<Option<Session>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Login {
        const NAME: &'static str = "Login";
        type Type = super::Login;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            OfflineBanner::ensure_type();

            Self::bind_template(klass);
            Self::bind_template_callbacks(klass);

            klass.set_css_name("login");
            klass.set_accessible_role(gtk::AccessibleRole::Group);

            klass.install_action_async("login.sso", None, |obj, _, _| async move {
                obj.imp().init_matrix_sso_login().await;
            });

            klass.install_action_async("login.open-advanced", None, |obj, _, _| async move {
                obj.imp().open_advanced_dialog().await;
            });

            klass.install_action("login.create-account", None, |obj, _, _| {
                obj.imp().start_create_account();
            });

            klass.install_action("login.reset-password", None, |obj, _, _| {
                obj.imp().show_reset_password_page();
            });
        }

        fn instance_init(obj: &InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Login {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            let monitor = gio::NetworkMonitor::default();
            monitor.connect_network_changed(clone!(
                #[weak]
                obj,
                move |_, available| {
                    obj.action_set_enabled("login.sso", available);
                }
            ));
            obj.action_set_enabled("login.sso", monitor.is_network_available());

            self.navigation.connect_visible_page_notify(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.visible_page_changed();
                }
            ));
        }

        fn dispose(&self) {
            self.drop_client();
            self.drop_session();
        }
    }

    impl WidgetImpl for Login {
        fn grab_focus(&self) -> bool {
            match self.visible_page() {
                LoginPage::Greeter => self.greeter.grab_focus(),
                LoginPage::Homeserver => self.homeserver_page.grab_focus(),
                LoginPage::Method => self.method_page.grab_focus(),
                LoginPage::Register => self.register_page.grab_focus(),
                LoginPage::ResetPassword => self.reset_password_page.grab_focus(),
                LoginPage::InBrowser => self.in_browser_page.grab_focus(),
                LoginPage::SessionSetup => {
                    if let Some(session_setup) = self.session_setup() {
                        session_setup.grab_focus()
                    } else {
                        false
                    }
                }
                LoginPage::Completed => self.done_button.grab_focus(),
            }
        }
    }

    impl BinImpl for Login {}
    impl AccessibleImpl for Login {}

    #[gtk::template_callbacks]
    impl Login {
        /// The visible page of the view.
        pub(super) fn visible_page(&self) -> LoginPage {
            LoginPage::from_tag(
                &self
                    .navigation
                    .visible_page()
                    .expect("Login navigation view should always have a visible page")
                    .tag()
                    .expect("Login navigation page should always have a tag"),
            )
        }

        /// Go back one page of the login flow, if there is one to go back to.
        ///
        /// Returns whether a page was popped. See `Window::close_request()`.
        #[cfg(target_os = "android")]
        pub(super) fn handle_back_navigation(&self) -> bool {
            self.navigation.pop()
        }

        /// Set whether auto-discovery is enabled.
        pub fn set_autodiscovery(&self, autodiscovery: bool) {
            if self.autodiscovery.get() == autodiscovery {
                return;
            }

            self.autodiscovery.set(autodiscovery);
            self.obj().notify_autodiscovery();
        }

        /// Start creating an account.
        ///
        /// The homeserver page is the same one the log-in flow uses; what
        /// happens after it is what differs.
        fn start_create_account(&self) {
            self.purpose.set(LoginPurpose::CreateAccount);
            self.navigation.push_by_tag(LoginPage::Homeserver.tag());
        }

        /// Get the session setup view, if any.
        pub(super) fn session_setup(&self) -> Option<SessionSetupView> {
            self.navigation
                .find_page(LoginPage::SessionSetup.tag())
                .and_downcast()
        }

        /// The visible page changed.
        fn visible_page_changed(&self) {
            match self.visible_page() {
                LoginPage::Greeter => {
                    self.clean();
                }
                LoginPage::Homeserver => {
                    // Drop the client because it is bound to the homeserver.
                    self.drop_client();
                    // Drop the session because it is bound to the homeserver and account.
                    self.drop_session();
                    self.method_page.clean();
                    self.register_page.clean();
                    self.reset_password_page.clean();
                }
                LoginPage::Method => {
                    // Drop the session because it is bound to the account.
                    self.drop_session();
                }
                _ => {}
            }
        }

        /// The Matrix client.
        pub(super) async fn client(&self) -> Option<Client> {
            if let Some(client) = self.client.borrow().clone() {
                return Some(client);
            }

            // If the client was dropped, try to recreate it.
            let client = self.homeserver_page.build_client().await.ok();
            self.set_client(client.clone());

            client
        }

        /// Set the Matrix client.
        pub(super) fn set_client(&self, client: Option<Client>) {
            self.client.replace(client);
        }

        /// Drop the Matrix client.
        pub(super) fn drop_client(&self) {
            if let Some(client) = self.client.take() {
                // The `Client` needs to access a tokio runtime when it is dropped.
                let _guard = RUNTIME.enter();
                drop(client);
            }
        }

        /// Drop the session and clean up its data from the system.
        ///
        /// Backing out of the session setup must not leave a device logged in
        /// on the homeserver that nothing here knows about anymore, so the
        /// outcome is waited for and said: a line in the log when the device
        /// is gone, and a toast when it could not be removed. In that case
        /// the session's data is left where it is, so that the account shows
        /// up at the next launch and can be logged out from there.
        fn drop_session(&self) {
            if let Some(session) = self.session.take() {
                let obj_weak = self.obj().downgrade();

                spawn!(async move {
                    let session_id = session.session_id().to_owned();

                    if session.log_out().await.is_ok() {
                        info!(
                            session = session_id,
                            "The session that was being set up was logged out"
                        );
                        return;
                    }

                    error!(
                        session = session_id,
                        "The session that was being set up is still logged in on the homeserver"
                    );
                    if let Some(obj) = obj_weak.upgrade() {
                        toast!(
                            obj,
                            gettext(
                                "Could not log out of the account that was being added. It is still logged in on the homeserver."
                            )
                        );
                    }
                });
            }
        }

        /// Open the login advanced dialog.
        async fn open_advanced_dialog(&self) {
            let obj = self.obj();
            let dialog = LoginAdvancedDialog::new();
            obj.bind_property("autodiscovery", &dialog, "autodiscovery")
                .sync_create()
                .bidirectional()
                .build();
            dialog.run_future(&*obj).await;
        }

        /// Prepare to log in via the OAuth 2.0 API.
        pub(super) async fn init_oauth_login(&self) {
            let Some(client) = self.client.borrow().clone() else {
                return;
            };

            let create_account = self.purpose.get() == LoginPurpose::CreateAccount;
            if create_account && !self.supports_oauth_account_creation(&client).await {
                toast!(
                    self.obj(),
                    gettext("This homeserver does not allow creating an account from here")
                );
                return;
            }

            let Ok((redirect_uri, local_server_handle)) = spawn_local_server().await else {
                return;
            };

            let oauth = client.oauth();
            let handle = spawn_tokio!(async move {
                let mut builder =
                    oauth.login(redirect_uri, None, Some(client_registration_data()), None);

                if create_account {
                    // The standard's own way to say "this person has no account
                    // yet", from OpenID Connect's prompt=create.
                    builder = builder.prompt(vec![Prompt::Create]);
                }

                builder.build().await
            });

            let authorization_data = match handle.await.expect("task was not aborted") {
                Ok(authorization_data) => authorization_data,
                Err(error) => {
                    warn!("Could not construct OAuth 2.0 authorization URL: {error}");
                    toast!(self.obj(), gettext("Could not set up login"));
                    return;
                }
            };

            self.show_in_browser_page(
                local_server_handle,
                LoginInBrowserData::Oauth(authorization_data),
            );
        }

        /// Prepare to log in via the Matrix native API.
        pub(super) async fn init_matrix_login(&self) {
            let Some(client) = self.client.borrow().clone() else {
                return;
            };

            if self.purpose.get() == LoginPurpose::CreateAccount {
                // Whether the homeserver allows registration, and what it asks
                // for, is only answered by the register endpoint itself.
                self.show_register_page(&client.homeserver());
                return;
            }

            let matrix_auth = client.matrix_auth();
            let handle = spawn_tokio!(async move { matrix_auth.get_login_types().await });

            let login_types = match handle.await.expect("task was not aborted") {
                Ok(response) => response.flows,
                Err(error) => {
                    warn!("Could not get available Matrix login types: {error}");
                    toast!(self.obj(), gettext("Could not set up login"));
                    return;
                }
            };

            let supports_password = login_types
                .iter()
                .any(|login_type| matches!(login_type, LoginType::Password(_)));
            let supports_sso = login_types
                .iter()
                .any(|login_type| matches!(login_type, LoginType::Sso(_)));

            if supports_password {
                let server_name = self.server_name();

                self.show_method_page(&client.homeserver(), server_name.as_ref(), supports_sso);
            } else {
                self.init_matrix_sso_login().await;
            }
        }

        /// Prepare to log in via the Matrix SSO API.
        pub(super) async fn init_matrix_sso_login(&self) {
            let Some(client) = self.client.borrow().clone() else {
                return;
            };

            let Ok((redirect_uri, local_server_handle)) = spawn_local_server().await else {
                return;
            };

            let matrix_auth = client.matrix_auth();
            let handle = spawn_tokio!(async move {
                matrix_auth
                    .get_sso_login_url(redirect_uri.as_str(), None)
                    .await
            });

            match handle.await.expect("task was not aborted") {
                Ok(url) => {
                    let url = Url::parse(&url).expect("Matrix SSO URL should be a valid URL");
                    self.show_in_browser_page(local_server_handle, LoginInBrowserData::Matrix(url));
                }
                Err(error) => {
                    warn!("Could not build Matrix SSO URL: {error}");
                    toast!(self.obj(), gettext("Could not set up login"));
                }
            }
        }

        /// Whether the homeserver says it can create an account in the
        /// browser.
        ///
        /// A server that does not advertise `create` among its prompts is
        /// allowed to ignore the parameter, which would silently show a log-in
        /// page to somebody who has no account.
        async fn supports_oauth_account_creation(&self, client: &Client) -> bool {
            let oauth = client.oauth();
            let handle = spawn_tokio!(async move { oauth.server_metadata().await });

            match handle.await.expect("task was not aborted") {
                Ok(metadata) => metadata.prompt_values_supported.contains(&Prompt::Create),
                Err(error) => {
                    warn!("Could not get authorization server metadata: {error}");
                    false
                }
            }
        }

        /// Show the page to chose a login method with the given data.
        fn show_method_page(
            &self,
            homeserver: &Url,
            server_name: Option<&OwnedServerName>,
            supports_sso: bool,
        ) {
            self.method_page
                .update(homeserver, server_name, supports_sso);
            self.navigation.push_by_tag(LoginPage::Method.tag());
        }

        /// Show the page to set a new password after forgetting one.
        ///
        /// Only reachable from the password login page, which only a homeserver
        /// with the native API ever shows.
        fn show_reset_password_page(&self) {
            let Some(client) = self.client.borrow().clone() else {
                return;
            };

            let server_name = self.server_name();

            self.reset_password_page
                .update(&client.homeserver(), server_name.as_ref());
            self.navigation.push_by_tag(LoginPage::ResetPassword.tag());
        }

        /// Go back to the previous page.
        pub(super) fn pop_page(&self) {
            self.navigation.pop();
        }

        /// Show the page to create an account on the given homeserver.
        fn show_register_page(&self, homeserver: &Url) {
            let server_name = self.server_name();

            self.register_page.update(homeserver, server_name.as_ref());
            self.navigation.push_by_tag(LoginPage::Register.tag());
        }

        /// The name of the server that was chosen, when it is a domain name.
        fn server_name(&self) -> Option<OwnedServerName> {
            self.homeserver_page.server_name()
        }

        /// Show the page to log in with the browser with the given data.
        fn show_in_browser_page(
            &self,
            local_server_handle: RedirectHandle,
            data: LoginInBrowserData,
        ) {
            self.in_browser_page.set_up(local_server_handle, data);
            self.navigation.push_by_tag(LoginPage::InBrowser.tag());
        }

        /// Create the session after a successful login.
        pub(super) async fn create_session(&self) {
            let client = self.client().await.expect("client should be constructed");

            match Session::create(&client).await {
                Ok(session) => {
                    self.init_session(session).await;
                }
                Err(error) => {
                    warn!("Could not create session: {error}");
                    toast!(self.obj(), error.to_user_facing());

                    self.navigation.pop();
                }
            }
        }

        /// Initialize the given session.
        async fn init_session(&self, session: Session) {
            let setup_view = SessionSetupView::new(&session);
            setup_view.connect_completed(clone!(
                #[weak(rename_to = imp)]
                self,
                move |_| {
                    imp.navigation.push_by_tag(LoginPage::Completed.tag());
                }
            ));
            self.navigation.push(&setup_view);

            self.drop_client();
            self.session.replace(Some(session.clone()));

            // Save ID of logging in session to GSettings
            let settings = Application::default().settings();
            if let Err(err) =
                settings.set_string(SETTINGS_KEY_CURRENT_SESSION, session.session_id())
            {
                warn!("Could not save current session: {err}");
            }

            let session_info = session.info().clone().into_inner();

            if Secret::store_session(session_info).await.is_err() {
                toast!(self.obj(), gettext("Could not store session"));
            }

            session.prepare().await;
        }

        /// Finish the login process and show the session.
        #[template_callback]
        fn finish_login(&self) {
            let Some(window) = self.obj().root().and_downcast::<Window>() else {
                return;
            };

            if let Some(session) = self.session.take() {
                window.add_session(session);
            }

            self.clean();
        }

        /// Reset the login stack.
        pub(super) fn clean(&self) {
            // Clean pages.
            self.homeserver_page.clean();
            self.method_page.clean();
            self.register_page.clean();
            self.reset_password_page.clean();

            // Clean data.
            self.purpose.set(LoginPurpose::LogIn);
            self.set_autodiscovery(true);
            self.drop_client();
            self.drop_session();

            // Reinitialize UI.
            self.navigation.pop_to_tag(LoginPage::Greeter.tag());
            self.unfreeze();
        }

        /// Freeze the login screen.
        pub(super) fn freeze(&self) {
            self.navigation.set_sensitive(false);
        }

        /// Unfreeze the login screen.
        pub(super) fn unfreeze(&self) {
            self.navigation.set_sensitive(true);
        }
    }
}

glib::wrapper! {
    /// A widget managing the login flows.
    pub struct Login(ObjectSubclass<imp::Login>)
        @extends gtk::Widget, adw::Bin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Login {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Go back one page of the login flow, if there is one to go back to.
    ///
    /// Returns whether a page was popped. See `Window::close_request()`.
    #[cfg(target_os = "android")]
    pub(crate) fn handle_back_navigation(&self) -> bool {
        self.imp().handle_back_navigation()
    }

    /// Set the Matrix client.
    fn set_client(&self, client: Option<Client>) {
        self.imp().set_client(client);
    }

    /// The Matrix client.
    async fn client(&self) -> Option<Client> {
        self.imp().client().await
    }

    /// Drop the Matrix client.
    fn drop_client(&self) {
        self.imp().drop_client();
    }

    /// Freeze the login screen.
    fn freeze(&self) {
        self.imp().freeze();
    }

    /// Unfreeze the login screen.
    fn unfreeze(&self) {
        self.imp().unfreeze();
    }

    /// Prepare to log in via the OAuth 2.0 API.
    async fn init_oauth_login(&self) {
        self.imp().init_oauth_login().await;
    }

    /// Prepare to log in via the Matrix native API.
    async fn init_matrix_login(&self) {
        self.imp().init_matrix_login().await;
    }

    /// Create the session after a successful login.
    async fn create_session(&self) {
        self.imp().create_session().await;
    }

    /// Go back to the previous page.
    fn pop_page(&self) {
        self.imp().pop_page();
    }
}

/// The embedder half of the OAuth 2.0 client registration, for the core.
///
/// The same values `client_registration_data()` below builds the metadata
/// from, handed to `commune_core::config` so a login through the core
/// registers the client the same way this module does.
pub(crate) fn oauth_client_config() -> commune_core::config::OAuthClientConfig {
    let (redirect_uris, client_uri) = registration_uris();

    commune_core::config::OAuthClientConfig {
        client_uri,
        redirect_uris,
    }
}

/// The redirect URIs to register and the client URI to register them under.
fn registration_uris() -> (Vec<Url>, Url) {
    // Everywhere but Android, register the IPv4 and IPv6 localhost APIs, since
    // that is what the local server redirects to. On Android there is no local
    // server — see `local_server::RedirectHandle` — so the fixed custom-scheme
    // URI it uses instead is registered, and it alone, since it has to match
    // exactly what the authorization request sends.
    #[cfg(not(target_os = "android"))]
    let redirect_uris = {
        let ipv4_localhost_uri = Url::parse(&format!("http://{}/", Ipv4Addr::LOCALHOST))
            .expect("IPv4 localhost address should be a valid URL");
        let ipv6_localhost_uri = Url::parse(&format!("http://[{}]/", Ipv6Addr::LOCALHOST))
            .expect("IPv6 localhost address should be a valid URL");
        vec![ipv4_localhost_uri, ipv6_localhost_uri]
    };
    #[cfg(target_os = "android")]
    let redirect_uris = vec![
        Url::parse(local_server::ANDROID_REDIRECT_URI)
            .expect("Android redirect URI should be a valid URL"),
    ];

    // Everywhere but Android, `client_uri` is just the project's homepage.
    // matrix.org's authorization server (matrix-authentication-service)
    // additionally requires it for a native client whose redirect scheme is
    // not `https`: its `client_registration.rego` policy checks that the
    // scheme's dot-separated labels, read left to right, start with
    // `client_uri`'s host read right to left — the reverse-DNS convention the
    // scheme itself follows. `github.com` reversed is `com.github`, which is
    // not a prefix of `io.github.steeb-k.commune`, so registration is refused
    // with `invalid_redirect_uri` if this stays the plain homepage URL.
    // `steeb-k.github.io` reversed is `io.github.steeb-k`, which is — the same
    // domain `ANDROID_REDIRECT_URI`'s scheme is derived from.
    #[cfg(target_os = "android")]
    let client_uri =
        Url::parse("https://steeb-k.github.io/").expect("Android client URI should be a valid URL");
    #[cfg(not(target_os = "android"))]
    let client_uri =
        Url::parse(APP_HOMEPAGE_URL).expect("application homepage URL should be a valid URL");

    (redirect_uris, client_uri)
}

/// Client registration data for the OAuth 2.0 API.
fn client_registration_data() -> ClientRegistrationData {
    let (redirect_uris, client_uri) = registration_uris();

    let mut client_metadata = ClientMetadata::new(
        ApplicationType::Native,
        vec![OAuthGrantType::AuthorizationCode { redirect_uris }],
        Localized::new(client_uri, None),
    );
    client_metadata.client_name = Some(Localized::new(APP_NAME.to_owned(), None));

    Raw::new(&client_metadata)
        .expect("client metadata should serialize to JSON successfully")
        .into()
}
