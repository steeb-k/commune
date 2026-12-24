// Polls: what goes inside the bubble of one, and the page that makes one.
// The counting is the core's (`FfiPoll`, doc/polls.md); what is here is the
// drawing, and the vote shown before the server has it.
package io.github.steeb_k.commune.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.CheckBox
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.RadioButtonChecked
import androidx.compose.material.icons.outlined.CheckBoxOutlineBlank
import androidx.compose.material.icons.outlined.Poll
import androidx.compose.material.icons.outlined.RadioButtonUnchecked
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.github.steeb_k.commune.CommuneState
import io.github.steeb_k.commune.core.FfiPoll
import io.github.steeb_k.commune.core.FfiTimelineItem

/// The fewest and the most answers a poll made here has: the core refuses
/// anything else, and the page does not let it be asked for.
private const val MIN_POLL_ANSWERS = 2
private const val MAX_POLL_ANSWERS = 20

/// The IDs of the answers our own vote counts for.
internal fun FfiPoll.ownSelections(): List<String> =
    answers.filter { it.isOwnVote }.map { it.id }

/// The poll as it will stand once the given vote of ours has landed: the
/// selection marks moved, and the counts with them where the counts may be
/// seen. `pending` is null when no vote is on its way, and the poll is
/// returned as it is; it is also returned as it is once the server's count
/// already has the vote.
internal fun pollWithPending(poll: FfiPoll, pending: List<String>?): FfiPoll {
    if (pending == null) return poll
    val before = poll.ownSelections().toSet()
    val after = pending.toSet()
    if (before == after) return poll

    val answers = poll.answers.map { answer ->
        val was = answer.id in before
        val now = answer.id in after
        var votes = answer.votes
        if (poll.resultsVisible) {
            if (was && !now && votes > 0uL) votes -= 1uL
            if (!was && now) votes += 1uL
        }
        answer.copy(votes = votes, isOwnVote = now)
    }
    var voters = poll.totalVoters
    if (before.isEmpty() && after.isNotEmpty()) voters += 1uL
    if (before.isNotEmpty() && after.isEmpty() && voters > 0uL) voters -= 1uL

    return poll.copy(answers = answers, totalVoters = voters)
}

/// "1 vote", "3 votes".
internal fun voteCount(count: ULong): String = if (count == 1uL) "1 vote" else "$count votes"

/// What is under the answers: how many voted, and what state the poll is in.
internal fun pollFooter(poll: FfiPoll): String = when {
    poll.isEnded -> "Final results · ${voteCount(poll.totalVoters)}"
    !poll.resultsVisible -> "Results are shown when the poll ends"
    poll.totalVoters == 0uL -> "No votes yet"
    else -> voteCount(poll.totalVoters)
}

/// The inside of a poll's bubble: the question, one row an answer — a mark
/// that says whether it is chosen, a bar and a count where the results may
/// be seen — and a line under them saying how many voted, or that the
/// results are final, or that they are being kept back.
///
/// A tap on an answer votes for it, and on a chosen one takes the vote
/// back; the row changes at once and the core is told, and the vote is put
/// back as it was if the send fails. A long press anywhere is the bubble's.
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun PollBody(
    state: CommuneState,
    event: FfiTimelineItem.Event,
    sent: FfiPoll,
    onLongPress: () -> Unit,
) {
    val eventId = event.eventId
    val pending = eventId?.let { state.pendingPollVotes[it] }
    val poll = pollWithPending(sent, pending)

    // The server's count has caught up with the vote: what is shown is the
    // poll itself again.
    val settled = pending != null && sent.ownSelections().toSet() == pending.toSet()
    LaunchedEffect(settled) {
        if (settled && eventId != null) state.pollVoteSettled(eventId)
    }

    val multiple = poll.maxSelections > 1uL
    // A poll that never reached the server has nothing to vote in yet.
    val votable = !poll.isEnded && eventId != null
    val dim = MaterialTheme.colorScheme.onSurfaceVariant

    Column(modifier = Modifier.fillMaxWidth()) {
        Row(verticalAlignment = Alignment.Top) {
            Icon(
                Icons.Outlined.Poll,
                contentDescription = "Poll",
                tint = dim,
                modifier = Modifier.padding(top = 2.dp).size(18.dp),
            )
            Spacer(Modifier.size(6.dp))
            Text(
                poll.question,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onSurface,
            )
        }
        if (votable) {
            Text(
                if (multiple) "Choose up to ${poll.maxSelections}" else "Choose one",
                style = MaterialTheme.typography.labelSmall,
                color = dim,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        Spacer(Modifier.height(6.dp))

        for (answer in poll.answers) {
            val fraction = if (poll.resultsVisible && poll.totalVoters > 0uL) {
                (answer.votes.toFloat() / poll.totalVoters.toFloat()).coerceIn(0f, 1f)
            } else {
                0f
            }
            val described = buildString {
                append(answer.text)
                if (answer.isOwnVote) append(", your vote")
                if (poll.resultsVisible) append(", ${voteCount(answer.votes)}")
                if (answer.isWinner) append(", winner")
            }
            Box(
                modifier = Modifier
                    .padding(vertical = 2.dp)
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(MaterialTheme.colorScheme.surface.copy(alpha = 0.55f))
                    .combinedClickable(
                        onClickLabel = if (answer.isOwnVote) "Take back vote" else "Vote",
                        onClick = {
                            if (state.selectMode) {
                                state.toggleSelected(event.uniqueId)
                            } else if (votable) {
                                state.pressPollAnswer(event, sent, answer.id)
                            }
                        },
                        onLongClick = onLongPress,
                    ),
            ) {
                // The bar is behind the words and as wide as the answer's
                // share of the voters; the row's own height is the words'.
                if (fraction > 0f) {
                    Box(modifier = Modifier.matchParentSize()) {
                        Box(
                            modifier = Modifier
                                .fillMaxHeight()
                                .fillMaxWidth(fraction)
                                .background(
                                    MaterialTheme.colorScheme.primary.copy(
                                        alpha = if (answer.isWinner) 0.38f else 0.22f,
                                    ),
                                ),
                        )
                    }
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 10.dp, vertical = 9.dp),
                ) {
                    // A poll that has ended has nothing left to choose, so
                    // the mark only says where our own vote went.
                    val mark = when {
                        poll.isEnded -> if (answer.isOwnVote) Icons.Filled.CheckCircle else null
                        multiple -> if (answer.isOwnVote) {
                            Icons.Filled.CheckBox
                        } else {
                            Icons.Outlined.CheckBoxOutlineBlank
                        }
                        else -> if (answer.isOwnVote) {
                            Icons.Filled.RadioButtonChecked
                        } else {
                            Icons.Outlined.RadioButtonUnchecked
                        }
                    }
                    if (mark != null) {
                        Icon(
                            mark,
                            contentDescription = null,
                            tint = if (answer.isOwnVote) MaterialTheme.colorScheme.primary else dim,
                            modifier = Modifier.size(20.dp),
                        )
                    } else {
                        Spacer(Modifier.size(20.dp))
                    }
                    Spacer(Modifier.size(8.dp))
                    Text(
                        answer.text,
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = if (answer.isWinner) FontWeight.Bold else FontWeight.Normal,
                        color = MaterialTheme.colorScheme.onSurface,
                        // What a screen reader says for the answer, in
                        // place of its bare words.
                        modifier = Modifier
                            .weight(1f)
                            .semantics { contentDescription = described },
                    )
                    if (poll.resultsVisible) {
                        Spacer(Modifier.size(8.dp))
                        Text(
                            answer.votes.toString(),
                            style = MaterialTheme.typography.labelLarge,
                            fontWeight = if (answer.isWinner) FontWeight.Bold else FontWeight.Normal,
                            color = if (answer.isWinner) MaterialTheme.colorScheme.onSurface else dim,
                            maxLines = 1,
                            overflow = TextOverflow.Clip,
                        )
                    }
                }
            }
        }

        // The line names the voters when it is tapped, once there are any
        // the core lets be named: never while the results are kept back,
        // and never for a poll the server has not seen.
        val canShowVoters = eventId != null && sent.resultsVisible && sent.totalVoters > 0uL
        var votersOpen by remember(eventId) { mutableStateOf(false) }
        Text(
            pollFooter(poll),
            style = MaterialTheme.typography.labelSmall,
            color = dim,
            modifier = Modifier
                .padding(top = 4.dp)
                .then(
                    if (canShowVoters) {
                        Modifier.combinedClickable(
                            onClickLabel = "View votes",
                            role = Role.Button,
                            onClick = {
                                if (state.selectMode) {
                                    state.toggleSelected(event.uniqueId)
                                } else {
                                    votersOpen = true
                                }
                            },
                            onLongClick = onLongPress,
                        ).padding(vertical = 4.dp)
                    } else {
                        Modifier
                    },
                ),
        )
        if (votersOpen && canShowVoters && eventId != null) {
            PollVotersSheet(state, eventId, sent) { votersOpen = false }
        }
    }
}

/// Who voted for each answer of a poll: a sheet with the answers in their
/// order, each with its count and under it the people whose vote counts
/// for it, drawn as the readers of a message are.
///
/// The names are asked of the core when the sheet opens and again whenever
/// the poll changes under it, rather than carried in every timeline item
/// (`pollVoters`, doc/polls.md). What is listed is what the server
/// counted, so a vote of our own that is still on its way is not in it.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun PollVotersSheet(
    state: CommuneState,
    eventId: String,
    poll: FfiPoll,
    onDismiss: () -> Unit,
) {
    // Null while the first answer is on its way.
    val voters by produceState<Map<String, List<String>>?>(null, eventId, poll) {
        val loaded = state.pollVoters(eventId)
        // A failed refresh keeps what was shown; a failed first load shows
        // the answers with nobody under them.
        if (loaded != null || value == null) value = loaded ?: emptyMap()
    }
    val dim = MaterialTheme.colorScheme.onSurfaceVariant

    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 24.dp)
                .padding(bottom = 24.dp),
        ) {
            Text(
                poll.question,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                pollFooter(poll),
                style = MaterialTheme.typography.bodySmall,
                color = dim,
            )

            for (answer in poll.answers) {
                Spacer(Modifier.height(16.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        answer.text,
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = if (answer.isWinner) FontWeight.Bold else FontWeight.Medium,
                        modifier = Modifier.weight(1f),
                    )
                    Spacer(Modifier.size(8.dp))
                    Text(
                        voteCount(answer.votes),
                        style = MaterialTheme.typography.labelMedium,
                        color = dim,
                    )
                }

                val userIds = voters?.get(answer.id)
                if (userIds == null) {
                    if (answer.votes > 0uL) {
                        Text(
                            "Loading…",
                            style = MaterialTheme.typography.bodySmall,
                            color = dim,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                    continue
                }
                for (userId in userIds) {
                    val member = state.composerMembers.find { it.userId == userId }
                    val name = member?.displayName ?: localpart(userId)
                    Row(
                        modifier = Modifier.padding(top = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (member != null) {
                            MemberAvatar(state, member, size = 32.dp)
                        } else {
                            InitialsAvatar(identifier = userId, name = name, size = 32.dp)
                        }
                        Spacer(Modifier.size(12.dp))
                        Column {
                            Text(
                                name,
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            Text(
                                userId,
                                style = MaterialTheme.typography.bodySmall,
                                color = dim,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }
}

/// Ask before a poll is ended, which cannot be taken back.
@Composable
internal fun EndPollDialog(onEnd: () -> Unit, onDismiss: () -> Unit) {
    androidx.compose.material3.AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("End Poll?") },
        text = {
            Text("Nobody will be able to vote after this, and the results will be final.")
        },
        confirmButton = {
            TextButton(onClick = onEnd) { Text("End Poll") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        },
    )
}

/// The page a poll is written on: the question, the answers — two to
/// start with, up to twenty — and the two things that can be decided
/// about it. A page over the whole window, as the attachment preview is,
/// since a list of answers and a keyboard do not fit in a dialog.
@Composable
internal fun PollCreatePage(state: CommuneState) {
    if (!state.pollComposerOpen) return

    var question by remember { mutableStateOf("") }
    val answers = remember { mutableStateListOf("", "") }
    var multiple by remember { mutableStateOf(false) }
    var undisclosed by remember { mutableStateOf(false) }

    val written = answers.count { it.isNotBlank() }
    val ready = question.isNotBlank() && written >= MIN_POLL_ANSWERS && !state.pollSending
    val close = { state.closePollComposer() }

    Dialog(
        onDismissRequest = close,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            // The page pads itself for the bars and the keyboard, as the
            // attachment preview does and for its reason.
            decorFitsSystemWindows = false,
        ),
    ) {
        Surface(
            color = MaterialTheme.colorScheme.surface,
            modifier = Modifier.fillMaxSize(),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(WindowInsets.safeDrawing.asPaddingValues()),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 4.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = close) {
                        Icon(Icons.Filled.Close, contentDescription = "Cancel")
                    }
                    Text(
                        "Create Poll",
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(
                        enabled = ready,
                        onClick = {
                            state.sendPoll(
                                question = question,
                                answers = answers.toList(),
                                disclosed = !undisclosed,
                                multiple = multiple,
                            )
                        },
                    ) { Text(if (state.pollSending) "Sending…" else "Send") }
                }

                Column(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 8.dp),
                ) {
                    OutlinedTextField(
                        value = question,
                        onValueChange = { question = it },
                        label = { Text("Question") },
                        keyboardOptions = KeyboardOptions(
                            capitalization = KeyboardCapitalization.Sentences,
                        ),
                        maxLines = 4,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Spacer(Modifier.height(16.dp))
                    Text(
                        "Answers",
                        style = MaterialTheme.typography.labelLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    for (index in answers.indices) {
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                        ) {
                            OutlinedTextField(
                                value = answers[index],
                                onValueChange = { answers[index] = it },
                                label = { Text("Answer ${index + 1}") },
                                keyboardOptions = KeyboardOptions(
                                    capitalization = KeyboardCapitalization.Sentences,
                                ),
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            // Two is the fewest a poll has, so the last two
                            // rows stay; they can be emptied instead.
                            IconButton(
                                enabled = answers.size > MIN_POLL_ANSWERS,
                                onClick = { answers.removeAt(index) },
                            ) {
                                Icon(
                                    Icons.Filled.Close,
                                    contentDescription = "Remove answer ${index + 1}",
                                )
                            }
                        }
                    }
                    if (answers.size < MAX_POLL_ANSWERS) {
                        TextButton(
                            onClick = { answers.add("") },
                            modifier = Modifier.padding(top = 4.dp),
                        ) {
                            Icon(Icons.Filled.Add, contentDescription = null)
                            Spacer(Modifier.size(6.dp))
                            Text("Add Answer")
                        }
                    } else {
                        Text(
                            "A poll has at most $MAX_POLL_ANSWERS answers",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 8.dp),
                        )
                    }

                    HorizontalDivider(modifier = Modifier.padding(vertical = 12.dp))

                    PollSwitchRow(
                        title = "Allow multiple answers",
                        subtitle = "Everyone may choose as many of the answers as they like",
                        checked = multiple,
                        onChange = { multiple = it },
                    )
                    PollSwitchRow(
                        title = "Show results only after the poll ends",
                        subtitle = "Until you end the poll, nobody sees how the others voted",
                        checked = undisclosed,
                        onChange = { undisclosed = it },
                    )
                    Spacer(Modifier.height(24.dp))
                }
            }
        }
    }
}

@Composable
private fun PollSwitchRow(
    title: String,
    subtitle: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp),
    ) {
        Column(modifier = Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.bodyLarge)
            Text(
                subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        Spacer(Modifier.size(12.dp))
        Switch(checked = checked, onCheckedChange = onChange)
    }
}
