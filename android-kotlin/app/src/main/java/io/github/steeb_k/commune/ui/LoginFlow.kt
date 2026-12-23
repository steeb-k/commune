// The login flow, mirroring the GTK pages: greeter → homeserver → password.
// Native idioms, same places for the same buttons.
//
// Every page after the greeter has a back arrow, every field is one line
// with a keyboard action — Next moves on, Done or Go presses the page's
// button — and an error is a plain sentence with the homeserver's own
// words behind "Details" (LoginErrors.kt).
package io.github.steeb_k.commune.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.TextButton
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState

private enum class LoginPage { Greeter, Homeserver, Method, Password, Register, Reset }

@Composable
fun LoginFlow(state: CommuneState) {
    var page by remember { mutableStateOf(LoginPage.Greeter) }
    var homeserver by remember { mutableStateOf("") }
    var useMatrixOrg by remember { mutableStateOf(true) }
    var creatingAccount by remember { mutableStateOf(false) }

    val resolvedHomeserver = if (useMatrixOrg) {
        "https://matrix.org"
    } else {
        homeserver.trim().let {
            if (it.contains("://")) it else "https://" + it
        }
    }

    // An error belongs to the page it happened on.
    val go: (LoginPage) -> Unit = {
        state.clearLoginError()
        page = it
    }

    when (page) {
        LoginPage.Greeter -> Greeter(
            // Adding an account to a session that is already up: the
            // greeter is one step in, and there is somewhere to go back to.
            onBack = if (state.addingAccount) {
                { state.cancelAddAccount() }
            } else {
                null
            },
            onLogIn = {
                creatingAccount = false
                go(LoginPage.Homeserver)
            },
            onCreateAccount = {
                creatingAccount = true
                go(LoginPage.Homeserver)
            },
        )

        LoginPage.Homeserver -> {
            BackHandler { go(LoginPage.Greeter) }
            HomeserverPage(
                state = state,
                onBack = { go(LoginPage.Greeter) },
                useMatrixOrg = useMatrixOrg,
                onUseMatrixOrg = { useMatrixOrg = it },
                homeserver = homeserver,
                onHomeserver = { homeserver = it },
                onNext = {
                    // Ask the homeserver what it offers before choosing a
                    // page, as the application's discovery does.
                    state.discoverLogin(resolvedHomeserver) { ok ->
                        if (!ok) return@discoverLogin
                        val methods = state.loginMethods
                        page = when {
                            creatingAccount -> LoginPage.Register
                            methods?.supportsOauth == true -> {
                                state.startBrowserLogin(oauth = true)
                                LoginPage.Method
                            }
                            methods?.supportsPassword == true -> LoginPage.Method
                            methods?.supportsSso == true -> {
                                state.startBrowserLogin(oauth = false)
                                LoginPage.Method
                            }
                            else -> LoginPage.Method
                        }
                    }
                },
            )
        }

        LoginPage.Method -> {
            BackHandler { go(LoginPage.Homeserver) }
            MethodPage(
                state = state,
                onBack = { go(LoginPage.Homeserver) },
                onPassword = { go(LoginPage.Password) },
                onSso = { state.startBrowserLogin(oauth = false) },
                onOauth = { state.startBrowserLogin(oauth = true) },
                onForgot = { go(LoginPage.Reset) },
            )
        }

        LoginPage.Password -> {
            BackHandler { go(LoginPage.Method) }
            PasswordPage(
                state = state,
                homeserver = resolvedHomeserver,
                onBack = { go(LoginPage.Method) },
            )
        }

        LoginPage.Register -> {
            BackHandler { go(LoginPage.Homeserver) }
            RegisterPage(
                state = state,
                homeserver = resolvedHomeserver,
                onBack = { go(LoginPage.Homeserver) },
            )
        }

        LoginPage.Reset -> {
            BackHandler { go(LoginPage.Method) }
            ResetPasswordPage(
                state = state,
                onBack = { go(LoginPage.Method) },
                onDone = { go(LoginPage.Method) },
            )
        }
    }
}

/// One line of a login page. Enter never reaches the text: a hardware
/// Enter (an emulator's keyboard, a Bluetooth one) is taken as the
/// keyboard action before the field sees it, and a line break that arrives
/// some other way — a paste — is dropped. A password used to gain a
/// trailing newline from Enter, show seventeen dots for sixteen
/// characters, and then be refused by the homeserver.
@Composable
private fun LoginField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    imeAction: ImeAction,
    onImeAction: () -> Unit,
    modifier: Modifier = Modifier,
    password: Boolean = false,
    keyboardType: KeyboardType = if (password) KeyboardType.Password else KeyboardType.Text,
    placeholder: String? = null,
    supportingText: String? = null,
    isError: Boolean = false,
) {
    var revealed by remember { mutableStateOf(false) }

    OutlinedTextField(
        value = value,
        onValueChange = { onValueChange(it.replace("\n", "").replace("\r", "")) },
        label = { Text(label) },
        placeholder = placeholder?.let { { Text(it) } },
        supportingText = supportingText?.let { { Text(it) } },
        isError = isError,
        singleLine = true,
        visualTransformation = if (password && !revealed) {
            PasswordVisualTransformation()
        } else {
            VisualTransformation.None
        },
        trailingIcon = if (password) {
            {
                IconButton(onClick = { revealed = !revealed }) {
                    Icon(
                        if (revealed) Icons.Filled.VisibilityOff else Icons.Filled.Visibility,
                        contentDescription = if (revealed) "Hide password" else "Show password",
                    )
                }
            }
        } else {
            null
        },
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = keyboardType,
            imeAction = imeAction,
        ),
        keyboardActions = KeyboardActions(onAny = { onImeAction() }),
        modifier = modifier
            .fillMaxWidth()
            .onPreviewKeyEvent { event ->
                if (event.key == Key.Enter || event.key == Key.NumPadEnter) {
                    if (event.type == KeyEventType.KeyUp) onImeAction()
                    true
                } else {
                    false
                }
            },
    )
}

/// The error under a login page's fields: the sentence, and behind
/// "Details" what the homeserver or the network stack actually said.
@Composable
private fun LoginErrorText(state: CommuneState) {
    val error = state.loginError ?: return
    val detail = state.loginErrorDetail
    var showDetail by remember(error, detail) { mutableStateOf(false) }

    Spacer(Modifier.height(12.dp))
    Text(error, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
    if (detail != null) {
        if (showDetail) {
            Spacer(Modifier.height(4.dp))
            Text(
                detail,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
            )
        } else {
            TextButton(onClick = { showDetail = true }) { Text("Details") }
        }
    }
}

/// The choice of login method, once discovery answered.
@Composable
private fun MethodPage(
    state: CommuneState,
    onBack: () -> Unit,
    onPassword: () -> Unit,
    onSso: () -> Unit,
    onOauth: () -> Unit,
    onForgot: () -> Unit,
) {
    val methods = state.loginMethods

    LoginColumn(onBack = onBack) {
        Text(
            "Log In",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            methods?.homeserverUrl.orEmpty(),
            style = MaterialTheme.typography.bodyMedium,
        )
        Spacer(Modifier.height(24.dp))

        if (methods?.supportsOauth == true) {
            Text(
                "This homeserver logs you in through its own website.",
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(16.dp))
            Button(onClick = onOauth, modifier = Modifier.widthIn(min = 260.dp)) {
                Text("Continue in Browser")
            }
        } else {
            if (methods?.supportsPassword == true) {
                Button(onClick = onPassword, modifier = Modifier.widthIn(min = 260.dp)) {
                    Text("Log In with Password")
                }
                Spacer(Modifier.height(12.dp))
            }
            if (methods?.supportsSso == true) {
                OutlinedButton(onClick = onSso, modifier = Modifier.widthIn(min = 260.dp)) {
                    Text("Log In with Single Sign-On")
                }
                Spacer(Modifier.height(12.dp))
            }
            androidx.compose.material3.TextButton(onClick = onForgot) {
                Text("Forgot Password?")
            }
        }

        LoginErrorText(state)
        if (state.loginBusy) {
            Spacer(Modifier.height(16.dp))
            LoadingRing(modifier = Modifier.size(56.dp))
        }
    }
}

/// Create an account: the register page, to the extent a headless
/// client can answer the homeserver's steps.
@Composable
private fun RegisterPage(state: CommuneState, homeserver: String, onBack: () -> Unit) {
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var confirm by remember { mutableStateOf("") }
    val focus = LocalFocusManager.current

    val ready = username.isNotBlank() && password.isNotEmpty() && confirm == password
    val submit = {
        if (ready && !state.loginBusy) {
            focus.clearFocus()
            state.register(username.trim(), password)
        }
    }

    LoginColumn(onBack = onBack) {
        Text(
            "Create Account",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(homeserver, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(24.dp))

        LoginField(
            value = username,
            onValueChange = { username = it },
            label = "Username",
            imeAction = ImeAction.Next,
            onImeAction = { focus.moveFocus(FocusDirection.Down) },
        )
        Spacer(Modifier.height(12.dp))
        LoginField(
            value = password,
            onValueChange = { password = it },
            label = "Password",
            password = true,
            imeAction = ImeAction.Next,
            onImeAction = { focus.moveFocus(FocusDirection.Down) },
        )
        Spacer(Modifier.height(12.dp))
        LoginField(
            value = confirm,
            onValueChange = { confirm = it },
            label = "Confirm Password",
            password = true,
            isError = confirm.isNotEmpty() && confirm != password,
            supportingText = if (confirm.isNotEmpty() && confirm != password) {
                "The passwords do not match"
            } else {
                null
            },
            imeAction = ImeAction.Done,
            onImeAction = submit,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            "Creating an account accepts the homeserver's terms of service.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )

        LoginErrorText(state)

        Spacer(Modifier.height(24.dp))
        if (state.loginBusy) {
            LoadingRing(modifier = Modifier.size(56.dp))
        } else {
            Button(
                onClick = submit,
                enabled = ready,
                modifier = Modifier.widthIn(min = 260.dp),
            ) {
                Text("Create Account")
            }
        }
    }
}

/// The email-token password reset: ask for the email, then set the new
/// password once the link was opened.
@Composable
private fun ResetPasswordPage(state: CommuneState, onBack: () -> Unit, onDone: () -> Unit) {
    var email by remember { mutableStateOf("") }
    var newPassword by remember { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    val emailSent = state.resetHandle != null
    val focus = LocalFocusManager.current

    val sendEmail = {
        if (email.contains("@") && !busy) {
            focus.clearFocus()
            busy = true
            error = null
            state.requestPasswordReset(email.trim()) { failure ->
                busy = false
                error = failure
            }
        }
    }
    val setPassword = {
        if (newPassword.isNotEmpty() && !busy) {
            focus.clearFocus()
            busy = true
            error = null
            state.resetPassword(newPassword) { failure ->
                busy = false
                if (failure == null) onDone() else error = failure
            }
        }
    }

    LoginColumn(onBack = onBack) {
        Text(
            "Reset Password",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(24.dp))

        if (!emailSent) {
            LoginField(
                value = email,
                onValueChange = { email = it },
                label = "Email Address",
                keyboardType = KeyboardType.Email,
                imeAction = ImeAction.Done,
                onImeAction = sendEmail,
            )
        } else {
            Text(
                "Open the link sent to $email, then set a new password here.",
                style = MaterialTheme.typography.bodyMedium,
                textAlign = TextAlign.Center,
            )
            Spacer(Modifier.height(12.dp))
            LoginField(
                value = newPassword,
                onValueChange = { newPassword = it },
                label = "New Password",
                password = true,
                imeAction = ImeAction.Done,
                onImeAction = setPassword,
            )
        }

        error?.let {
            Spacer(Modifier.height(12.dp))
            Text(it, color = MaterialTheme.colorScheme.error, textAlign = TextAlign.Center)
        }

        Spacer(Modifier.height(24.dp))
        if (busy) {
            LoadingRing(modifier = Modifier.size(56.dp))
        } else if (!emailSent) {
            Button(
                onClick = sendEmail,
                enabled = email.contains("@"),
                modifier = Modifier.widthIn(min = 260.dp),
            ) {
                Text("Send Reset Email")
            }
        } else {
            Button(
                onClick = setPassword,
                enabled = newPassword.isNotEmpty(),
                modifier = Modifier.widthIn(min = 260.dp),
            ) {
                Text("Set New Password")
            }
        }
    }
}

/// One centered, clamped login column — the Adw.Clamp of every GTK login
/// page. It keeps clear of the keyboard, so a page's button can always be
/// scrolled to (the homeserver page's Next used to sit under it), and it
/// carries the back arrow of a page that has somewhere to go back to.
@Composable
internal fun LoginColumn(onBack: (() -> Unit)? = null, content: @Composable () -> Unit) {
    Box(
        modifier = Modifier
            .fillMaxSize()
            .imePadding(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp)
                // Room for the back arrow above, the same again below so
                // the column still centers.
                .padding(vertical = if (onBack != null) 56.dp else 24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center,
        ) {
            Column(
                modifier = Modifier.widthIn(max = 400.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                content()
            }
        }
        if (onBack != null) {
            IconButton(
                onClick = onBack,
                modifier = Modifier
                    .align(Alignment.TopStart)
                    .padding(4.dp),
            ) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
            }
        }
    }
}

@Composable
private fun Greeter(onBack: (() -> Unit)?, onLogIn: () -> Unit, onCreateAccount: () -> Unit) {
    LoginColumn(onBack = onBack) {
        androidx.compose.material3.Icon(
            androidx.compose.ui.res.painterResource(
                io.github.steeb_k.commune.R.drawable.ic_app_symbolic
            ),
            contentDescription = null,
            tint = MaterialTheme.colorScheme.primary,
            modifier = Modifier.size(96.dp),
        )
        Spacer(Modifier.height(24.dp))
        Text(
            "Welcome to Commune",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(32.dp))
        Button(onClick = onLogIn, modifier = Modifier.widthIn(min = 260.dp)) {
            Text("Log In")
        }
        Spacer(Modifier.height(12.dp))
        OutlinedButton(
            onClick = onCreateAccount,
            modifier = Modifier.widthIn(min = 260.dp),
        ) {
            Text("Create Account")
        }
    }
}

/// One choice of homeserver. The whole row is the control — the label
/// used to be dead text beside a small circle that had to be hit exactly.
@Composable
private fun HomeserverChoice(label: String, selected: Boolean, onSelect: () -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier
            .fillMaxWidth()
            .selectable(selected = selected, role = Role.RadioButton, onClick = onSelect)
            .padding(horizontal = 4.dp, vertical = 12.dp),
    ) {
        RadioButton(selected = selected, onClick = null)
        Spacer(Modifier.size(12.dp))
        Text(label, style = MaterialTheme.typography.bodyLarge)
    }
}

@Composable
private fun HomeserverPage(
    state: CommuneState,
    onBack: () -> Unit,
    useMatrixOrg: Boolean,
    onUseMatrixOrg: (Boolean) -> Unit,
    homeserver: String,
    onHomeserver: (String) -> Unit,
    onNext: () -> Unit,
) {
    val focus = LocalFocusManager.current
    val urlFocus = remember { FocusRequester() }
    val ready = useMatrixOrg || homeserver.isNotBlank()
    val submit = {
        if (ready && !state.loginBusy) {
            focus.clearFocus()
            onNext()
        }
    }

    LoginColumn(onBack = onBack) {
        Text(
            "Choose a Homeserver",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(24.dp))

        HomeserverChoice("matrix.org", selected = useMatrixOrg) {
            focus.clearFocus()
            onUseMatrixOrg(true)
        }
        HomeserverChoice("Another Homeserver", selected = !useMatrixOrg) {
            onUseMatrixOrg(false)
        }

        if (!useMatrixOrg) {
            // Choosing "Another Homeserver" is asking to type one.
            LaunchedEffect(Unit) {
                if (homeserver.isEmpty()) urlFocus.requestFocus()
            }
            LoginField(
                value = homeserver,
                onValueChange = onHomeserver,
                label = "Homeserver URL",
                placeholder = "https://example.org",
                keyboardType = KeyboardType.Uri,
                supportingText = if (homeserver.isNotBlank() && !homeserver.contains("://")) {
                    "Will connect to https://${homeserver.trim()}"
                } else {
                    null
                },
                imeAction = ImeAction.Go,
                onImeAction = submit,
                modifier = Modifier.focusRequester(urlFocus),
            )
        }

        LoginErrorText(state)

        Spacer(Modifier.height(24.dp))
        if (state.loginBusy) {
            LoadingRing(modifier = Modifier.size(56.dp))
        } else {
            Button(
                onClick = submit,
                enabled = ready,
                modifier = Modifier.widthIn(min = 260.dp),
            ) {
                Text("Next")
            }
        }
    }
}

@Composable
private fun PasswordPage(state: CommuneState, homeserver: String, onBack: () -> Unit) {
    var username by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    val focus = LocalFocusManager.current

    val ready = username.isNotBlank() && password.isNotEmpty()
    val submit = {
        if (ready && !state.loginBusy) {
            focus.clearFocus()
            state.login(homeserver, username.trim(), password)
        }
    }

    LoginColumn(onBack = onBack) {
        Text(
            "Log In",
            style = MaterialTheme.typography.headlineMedium,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(homeserver, style = MaterialTheme.typography.bodyMedium)
        Spacer(Modifier.height(24.dp))

        LoginField(
            value = username,
            onValueChange = { username = it },
            label = "Matrix Username",
            // The e-mail keyboard, not because this is an address but
            // because it is the one every keyboard agrees never to
            // capitalize or correct: with the plain text type, some still
            // began "Alice" for "alice" in spite of being asked not to.
            keyboardType = KeyboardType.Email,
            imeAction = ImeAction.Next,
            onImeAction = { focus.moveFocus(FocusDirection.Down) },
        )
        Spacer(Modifier.height(12.dp))
        LoginField(
            value = password,
            onValueChange = { password = it },
            label = "Password",
            password = true,
            imeAction = ImeAction.Done,
            onImeAction = submit,
        )

        LoginErrorText(state)

        Spacer(Modifier.height(24.dp))
        if (state.loginBusy) {
            LoadingRing(modifier = Modifier.size(56.dp))
        } else {
            Button(
                onClick = submit,
                enabled = ready,
                modifier = Modifier.widthIn(min = 260.dp),
            ) {
                Text("Log In")
            }
        }
    }
}
