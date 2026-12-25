// Search inside a room: the server scans message bodies, most recent
// first — the GTK in-room search's server half (the local index for
// encrypted rooms comes later).
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.imePadding
import androidx.compose.ui.focus.focusRequester
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.R
import io.github.steeb_k.commune.core.FfiRoom


/// The body of a result with every word of the search marked in it. The
/// server matches words wherever they stand and in any order, so each
/// word of the term is looked for on its own, case ignored.
internal fun highlightMatches(
    body: String,
    term: String?,
    style: androidx.compose.ui.text.SpanStyle,
): androidx.compose.ui.text.AnnotatedString = androidx.compose.ui.text.buildAnnotatedString {
    append(body)
    val words = term.orEmpty().split(Regex("\\s+")).filter { it.isNotEmpty() }
    for (word in words) {
        var at = body.indexOf(word, ignoreCase = true)
        while (at >= 0) {
            addStyle(style, at, at + word.length)
            at = body.indexOf(word, at + word.length, ignoreCase = true)
        }
    }
}

@Composable
fun RoomSearchScreen(state: CommuneState, room: FfiRoom) {
    var query by state::roomSearchQuery
    val keyboard = androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    val focus = remember { androidx.compose.ui.focus.FocusRequester() }
    val search = {
        if (query.isNotBlank() && !state.roomSearchBusy) {
            keyboard?.hide()
            state.searchRoom(query.trim())
        }
    }
    // The page is for typing into: the cursor is in the field as it opens.
    // Not when it comes back with results, from a message one of them led
    // to: the keyboard would cover what was come back for.
    androidx.compose.runtime.LaunchedEffect(Unit) {
        if (state.roomSearchResults.isNotEmpty()) return@LaunchedEffect
        try {
            focus.requestFocus()
        } catch (_: IllegalStateException) {
        }
    }
    // Names as the room knows them; a sender who has left falls back to
    // the localpart of their ID.
    val names = remember(state.composerMembers) {
        state.composerMembers.associate { it.userId to it.displayName }
    }
    val highlight = androidx.compose.ui.text.SpanStyle(
        background = MaterialTheme.colorScheme.tertiary.copy(alpha = 0.30f),
        fontWeight = androidx.compose.ui.text.font.FontWeight.SemiBold,
    )

    Column(modifier = Modifier.fillMaxSize().imePadding()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = { state.closeRoomSearch() }) {
                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
            }
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text("Search in ${roomName(room)}") },
                singleLine = true,
                modifier = Modifier.weight(1f).focusRequester(focus),
                keyboardOptions = androidx.compose.foundation.text.KeyboardOptions(
                    imeAction = androidx.compose.ui.text.input.ImeAction.Search,
                ),
                keyboardActions = androidx.compose.foundation.text.KeyboardActions(
                    onSearch = { search() },
                ),
            )
            IconButton(
                enabled = query.isNotBlank() && !state.roomSearchBusy,
                onClick = search,
            ) {
                Icon(
                    painterResource(R.drawable.ic_system_search_symbolic),
                    contentDescription = "Search",
                )
            }
        }

        when {
            state.roomSearchBusy -> Column(
                modifier = Modifier.fillMaxSize(),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
            ) {
                androidx.compose.material3.CircularProgressIndicator()
                Spacer(Modifier.size(12.dp))
                Text(
                    "Searching…",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }

            state.roomSearchResults.isEmpty() -> Column(modifier = Modifier.padding(16.dp)) {
                val searched = state.roomSearchTerm
                Text(
                    when {
                        state.roomSearchError != null -> state.roomSearchError.orEmpty()
                        searched != null -> "No messages found for \u201c$searched\u201d."
                        else -> "Search the text of this room's messages."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (state.roomSearchError != null) {
                        MaterialTheme.colorScheme.error
                    } else {
                        MaterialTheme.colorScheme.onSurfaceVariant
                    },
                )
                // An encrypted room is searched on the device, and the
                // index only knows what arrived after it existed; the GTK
                // search page offers the same button in the same place.
                if (room.isEncrypted) {
                    // How far back the index goes in this room, which is
                    // what an empty answer most needs beside it.
                    val coverage = remember(room.roomId, searched) {
                        state.searchFill.coverageText(room.roomId)
                    }
                    if (coverage != null && state.roomSearchError == null) {
                        Spacer(Modifier.size(8.dp))
                        Text(
                            coverage,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                    Spacer(Modifier.size(8.dp))
                    androidx.compose.material3.OutlinedButton(
                        onClick = { state.reindexRoomSearch(query.trim()) },
                    ) { Text("Index the loaded messages") }
                }
            }

            else -> LazyColumn(state = state.roomSearchList, modifier = Modifier.fillMaxSize()) {
                items(state.roomSearchResults.size, key = { state.roomSearchResults[it].eventId }) {
                    val result = state.roomSearchResults[it]
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            // A result opens the room at its message.
                            .clickable { state.openSearchResult(result.eventId) }
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                names[result.sender]?.takeIf { it.isNotBlank() }
                                    ?: localpart(result.sender),
                                style = MaterialTheme.typography.labelLarge,
                                color = MaterialTheme.colorScheme.primary,
                                // A long name gives way to the date: it
                                // took the whole row, and the date stood
                                // on end in what was left, a letter wide.
                                maxLines = 1,
                                overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                                modifier = Modifier.weight(1f, fill = false),
                            )
                            Spacer(Modifier.size(8.dp))
                            Text(
                                // A result can be years old, and the day
                                // alone does not say which year.
                                Clock.dated(
                                    if (isThisYear(result.timestamp.toLong())) "MMM d" else "MMM d, yyyy",
                                    result.timestamp.toLong(),
                                ),
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                softWrap = false,
                            )
                        }
                        Text(
                            highlightMatches(result.body, state.roomSearchTerm, highlight),
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 6,
                            overflow = androidx.compose.ui.text.style.TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}
