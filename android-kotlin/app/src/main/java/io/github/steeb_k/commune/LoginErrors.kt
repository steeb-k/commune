// What a failed login is called on screen.
//
// The core hands back the SDK's own sentence — "the server returned an
// error: [403 / M_FORBIDDEN] Invalid username or password" — and the login
// pages used to print it as it came, `msg=` prefix and all. The sentence a
// person reads is chosen here instead, from the Matrix error code where
// there is one and from the shape of the transport failure where there is
// not, and the original is kept beside it for the page's "Details".
package io.github.steeb_k.commune

import io.github.steeb_k.commune.core.CoreException

/// Which step of the login flow failed: the same error code means a
/// different thing on each (a 403 at login is a wrong password, a 403 at
/// registration is a homeserver that is closed to new accounts).
enum class LoginStage { Discover, Login, Register }

/// A login failure: the plain sentence, and what the core actually said.
/// `detail` is null when it would only repeat the sentence.
data class LoginFailure(val message: String, val detail: String?)

fun describeLoginFailure(error: Exception, stage: LoginStage): LoginFailure {
    val raw = ((error as? CoreException.Failed)?.msg ?: error.message.orEmpty())
        .removePrefix("msg=")
        .trim()
    val message = loginSentence(raw, stage)
    return LoginFailure(message, raw.takeIf { it.isNotEmpty() && it != message })
}

private fun loginSentence(raw: String, stage: LoginStage): String {
    val text = raw.lowercase()
    fun has(vararg needles: String) = needles.any { text.contains(it.lowercase()) }

    return when {
        // Matrix error codes first: they are the homeserver saying exactly
        // what was wrong.
        has("M_USER_DEACTIVATED") -> "This account has been deactivated."
        has("M_LIMIT_EXCEEDED", "[429") ->
            "Too many attempts. Wait a moment, then try again."
        has("M_USER_IN_USE") -> "That username is already taken."
        has("M_EXCLUSIVE") -> "That username is reserved on this homeserver."
        has("M_INVALID_USERNAME") ->
            "That username is not allowed. Use lowercase letters, digits, " +
                "periods, hyphens and underscores."
        has("M_WEAK_PASSWORD", "M_PASSWORD_TOO_SHORT", "M_PASSWORD_NO_DIGIT",
            "M_PASSWORD_NO_UPPERCASE", "M_PASSWORD_NO_LOWERCASE",
            "M_PASSWORD_NO_SYMBOL", "M_PASSWORD_IN_DICTIONARY") ->
            "The homeserver turned that password down as too weak."
        has("M_FORBIDDEN", "[403") -> when (stage) {
            LoginStage.Login -> "The username or password is incorrect."
            LoginStage.Register -> "This homeserver is not accepting new accounts."
            LoginStage.Discover -> "The homeserver refused the connection."
        }
        has("M_UNKNOWN_TOKEN", "M_MISSING_TOKEN") ->
            "The login expired before it finished. Try again."
        has("M_NOT_FOUND", "M_UNRECOGNIZED", "[404") -> when (stage) {
            LoginStage.Discover -> "No Matrix homeserver was found at that address."
            LoginStage.Login -> "This homeserver does not offer that way of logging in."
            LoginStage.Register -> "This homeserver does not offer account creation here."
        }

        // Then the ways of never reaching a homeserver at all.
        has("certificate", "tls", "ssl") ->
            "The homeserver's security certificate could not be verified."
        has("timed out", "timeout") ->
            "The homeserver took too long to answer. Check your connection and try again."
        has("dns", "failed to lookup", "name or service not known",
            "no address associated", "connection refused", "error sending request",
            "tcp connect", "network is unreachable", "connect error") ->
            "Could not reach the homeserver. Check the address and your connection."
        has("[500", "[502", "[503", "[504") ->
            "The homeserver is having trouble. Try again in a little while."
        has("invalid url", "relative url", "invalid server name", "builder error") ->
            "That does not look like a homeserver address."

        // A sentence the core wrote itself ("This homeserver asks for steps
        // this app cannot answer yet") is already fit to show; only the
        // SDK's own error text is kept back for the details.
        raw.isNotEmpty() && !has("error", "[", "://", "{") -> raw

        else -> when (stage) {
            LoginStage.Discover -> "Could not reach the homeserver."
            LoginStage.Login -> "Could not log in."
            LoginStage.Register -> "Could not create the account."
        }
    }
}
