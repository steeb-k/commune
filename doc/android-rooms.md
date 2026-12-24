# The room list and the pages around a room on Android — downstream implementation notes

This file is the ledger for the Kotlin application's room list, invitation
page, Room Details, member list and member profile, Explore, the space page
and the picker a share from another app lands in. It was written for the
second fix round of the heavy-use pass of 22 December 2026, which is when
most of these stopped being a list of names with buttons. The GTK
application's versions of the same things are in `spaces.md`, `peeking.md`,
`reporting.md`, `mutual-rooms.md`, `room-tags.md` and `presence.md`, each of
which now has a section on what Android does with it. See `fork.md` for why
none of this goes upstream.

**Status: built on 22 December 2026 and compiled, never seen on a screen.**
The checks are in `doc/eyeball-android.md` under "The room list and the pages
around a room".

## What the core was asked for

One contiguous block in `commune-core/src/facade.rs`, above
`FfiUserSearchResult`, and four fields:

| Addition | What it is | Read by |
| --- | --- | --- |
| `room_invite(room_id)` → `FfiInvite` | The inviter's ID, name and avatar, from the SDK's `invite_details()` | the invitation page |
| `room_permalink(room_id)` | A matrix.to link with the SDK's routing, the bare room ID's link without | Copy Link, Share |
| `mark_room_unread(room_id)` | `Room::mark_as_unread` | the room list menu |
| `report_room`, `report_user` | The two reports `reporting.md` describes; the core had neither | the menus, the profile |
| `mutual_rooms(user_id)` | `fetch_mutual_rooms`, narrowed to rooms the session knows | the profile |
| `peek_room(room_id)` → `FfiPeekedMessage` | `Session::peek_room` | the sheet of a room not joined |
| `member_actions(room_id, user_id)` → `FfiMemberActions` | `Permissions::can_do_to_user` for kick, ban, unban and power level, `is_allowed_to(Invite)`, and our own level | the profile |
| `rooms_refusing_messages()` | The joined rooms whose power levels refuse us `m.room.message` | the share picker |
| `FfiRoom.direct_member_id` | `Room::direct_member_user_id` | the list's avatar and its tie-break |
| `FfiPublicRoom.avatar_url`, `.can_peek` | From the `RemoteRoom` the directory already returned | Explore |
| `FfiSpaceChild.avatar_url`, `.can_peek`, `.depth` | The same, and how many subspaces deep the flattened row sits | the space page |

Nothing was added for the latest message: `FfiRoom` already carried
`latest_event_body`, `latest_event_sender`, `latest_event_is_own` and
`latest_event_timestamp` for the notifications, and the list simply was not
drawing them.

`member_actions` and `rooms_refusing_messages` call
`Permissions::ensure_loaded()`, which reads the power levels from the store
and adds an event handler per room on first use. The picker therefore loads
the permissions of every joined room the first time it opens. The GTK
application does that for every room when it is built, so this is not new
work for the SDK, but it is the one call here that is not constant-time.

## The room list

`ui/SidebarScreen.kt`. A row is two lines: the name, a person icon when the
room is a direct chat, and the time of the latest message; under them the
latest message and the unread badge.

* **The preview** is `roomPreview()`: "You: …" for our own message, the bare
  body in a direct chat, "localpart: …" elsewhere. The sender is a localpart
  and not a display name because the room list has no member to ask and a
  lookup per row per sync is not worth a nicer word. A room whose latest
  event cannot be read — encrypted and not yet decrypted, or a state event —
  has an empty second line.
* **The time** is `shortTime()` in `ui/RoomActions.kt`: the time today,
  "Yesterday", a weekday within the week, a date before that. It is the
  latest message's own timestamp when there is one and the room's latest
  activity otherwise. It is not refreshed by a clock, only by the list
  changing, so a row can say a time after midnight that should have become
  "Yesterday". Any sync fixes it.
* **The badge** stops at "99+", and is the error color for a highlight. It
  counts the room's threads too; "Fixes from the fourth pass", below.
* **A direct chat** is marked by the icon wherever it is listed — this
  application, like the GTK one, lists a chat somebody else started under
  Rooms. Its avatar is `RoomListAvatar`: the room's own picture, and without
  one the other person's, read once per room through `room_member()` and
  kept in a map for the life of the process.
* **Two rooms of one name** — two people called the same — lead their second
  line with the other person's ID. `sharedNames` is every name more than one
  room in the list goes by.
* **Order** is latest activity, then name, then room ID. The last two exist
  for invitations, which often have no activity timestamp at all: without a
  second key their order changed from one sync to the next. An invitation
  has no time of its own to sort by; the SDK's `Invite` does not carry one.
  Favorites are not sorted by `m.tag` order (`room-tags.md`).

**The long-press menu** hangs from a box at the end of the row; it used to
hang from an empty box above the row, whose corner is the left edge of the
screen. Its entries, by what the room is:

| Entry | Offered for |
| --- | --- |
| Mark as Read / Mark as Unread | joined rooms, whichever applies; reading includes the threads |
| Notifications… | joined rooms; the level is read when the dialog opens |
| Move to Favorites / Rooms / Low Priority | as before |
| Accept Invitation | invitations |
| Copy Link | everything |
| Room Details | joined rooms; opens the room with its details in front, so Back lands in the room |
| Report Room… | everything, an invitation above all |
| Leave Room… / Leave Space… | joined rooms and spaces, behind a confirmation |
| Decline Invitation / Retract Request | invitations and knocks, without one |

Leaving had no confirmation, and one slip of a thumb left a private room for
good.

**New Room** starts with end-to-end encryption on for a private room, and
the switch is hidden for a space and for a public room, where it is also
forced off in what is sent, because encryption cannot be added to what was
already said. The GTK dialog's switch starts on as well
(`create_room_dialog.blp`); it started off until 22 December 2026, when the
desktop was made to follow the phone.

## The invitation page

`ui/InviteScreen.kt`, routed in `MainActivity` ahead of the room screen for a
room whose category is `Invited`. The room screen used to stand in, with an
empty timeline under a header that offered Search and Pinned.

The page shows the room's avatar, name, kind (direct chat or room), member
count when the invite carries one, whether it is encrypted, its topic, and
who sent it with their avatar and ID; then Decline and Accept, and under a
rule **Decline and Ignore User** and **Report Room**. Accept disables both
buttons and waits: the room list flips the category, `CommuneState.openRoom`
follows its list entry, and the router shows the room screen in the page's
place. Declining and ignoring is `declineInviteAndIgnore()`, which is the two
calls one after the other.

`openRoom()` still arms the timeline and typing listeners for an invitation,
as it did when the room screen drew it. Nothing reads them.

## Room Details

`ui/RoomDetailsScreen.kt` is a `SettingsPage` now, so its bar stays put. The
header is avatar, name and topic; the room ID left it. Under the header is a
strip of four buttons — **Invite** (the members page's dialog, made
`internal`), **Favorite** (which moves the room between Favorites and Rooms),
**Copy Link** and **Share** (the link, through the system sheet). At the foot,
under a rule: **Report Room**, **Leave Room** behind the same confirmation as
the list's, and **Room ID** with a Copy button.

## Members and the member profile

`ui/MembersScreen.kt`.

* **Order.** Joined members under three headings — Administrators (creators
  included), Moderators, Members — each with its count, sorted inside by
  power level, then name, then ID. Invited, Requested to Join and Banned
  follow as before.
* **Filter.** A field under the bar matches the name or the ID.
* **Presence.** The dot moved onto the avatar's corner, so names line up
  with or without one. It is drawn for every joined member or for none:
  when sync has told us the presence of at least one member of the room,
  everyone gets a dot and an unknown presence is a hollow ring; when it has
  told us about nobody — a homeserver with presence off — no dot is drawn at
  all. The presences are read in one pass off the main thread whenever the
  member list changes, not once per row.

Tapping a member opens `MemberProfileSheet`, a bottom sheet: avatar, name,
the ID (tap to copy), a line of role, membership, presence and status
message; **Message**, which opens or creates the direct chat and closes the
members page and the details behind it; **Shared Rooms**, from
`mutual_rooms()`, drawn only when there are some; then Verify User, Ignore,
Report to Administrator; then, under a Moderation heading, only what applies
and what `member_actions()` allows:

* a role is offered when it is not the one the member has and is not above
  our own level — so no "Make Default" for a default member, and no Make
  Administrator from a moderator;
* Remove from Room for a joined member, Revoke Invitation for an invited
  one, Deny Request for a knock — all three are a kick;
* Ban, or Unban for somebody banned.

Make Administrator, the three kicks, Ban, Ignore and Report are confirmed
first. The heading itself is left out when nothing under it is allowed. The
sheet looks its member up in the list again on every update, so a role
changed from the sheet is the role the sheet then shows, and a failure is
printed in the sheet instead of closing it. Our own profile has no actions.

The roles are still the literal levels 100, 50 and 0, as the dialog this
replaced had them; a room whose `users_default` is not 0 gets "Reset to
Default Role" setting 0 all the same.

## Explore

`ui/ExploreScreen.kt`. A row shows the room's avatar, name, address, member
count ("1 member") and two lines of topic. Pressing a row opens a room
already joined; for any other it opens `RemoteRoomSheet`
(`ui/RoomActions.kt`): the whole topic, **Join**, and **Preview** when
`can_peek` — the last twenty messages as sender, time and plain text, which
is everything `peeking.md` allows a preview to be. A room the homeserver
will not let us read says so and leaves Join where it was. The row's button
reads Open once joined. A join that fails now says so in a toast; it used to
do nothing. The keyboard's search key searches.

## The space page

`ui/SpaceScreen.kt`. A header — avatar, name, member count, topic — scrolls
with the rooms. The bar has a menu: Copy Link, Report Space, Leave Space
behind a confirmation. Rows are indented by `depth`, a subspace says "Space"
and has an arrow once it is joined.

* A joined room opens. That closes the space view, as it always did, and
  Back from the room is the room list.
* A joined subspace opens as a space of its own. `CommuneState.spaceTrail`
  remembers the spaces it was reached through, and `spaceBack()` — the bar's
  arrow and the system Back — returns to the parent. `closeSpace()` still
  drops the whole trail, which is what opening a room wants.
* Anything not joined opens the same sheet as Explore, and keeps its Join
  button on the row.

Whether a child is joined is read from the room list, not from the
hierarchy's `is_joined`, which is as old as the last time the hierarchy was
fetched and counted rooms that had been left.

Nothing here administers a space: no adding or removing children, no
suggested flag, no ordering.

## The share picker

`ui/SharePickerDialog.kt` has its own dialog now and no longer borrows the
Forward picker from the room screen. The rooms are the joined ones, most
recently active first, with a filter field; a room in
`rooms_refusing_messages()` is left out. The list is drawn before the core
answers that question, so a refused room can be on screen for a moment and
then go.

The Forward picker was a second list in `ui/RoomScreen.kt`, unsorted,
unfiltered and offering every joined room. Since 23 December 2026 both are
`RoomPickerDialog` in `ui/SharePickerDialog.kt`, with a title each: the same
order, the same filter, the same refused rooms left out. A name that more
than one of the rooms goes by — two direct chats with people of one name —
has the other person's user ID under it, and the filter matches that ID too.
Two direct chats with the same person still read the same.

## The call button

Outside this ledger's pages but in the same round: a two-person room's top
bar had a voice button and a video button beside search, pins and the
avatar, which left the title about twelve characters. `RoomHeader` in
`ui/RoomScreen.kt` now has one call button that opens a menu of Voice Call
and Video Call, and the title ends in an ellipsis.

## Fixes of 23 December 2026

From the second heavy-use pass.

* **The list keeps its place.** Its `LazyListState` is
  `CommuneState.sidebarList` and no longer the composable's own, which was
  made anew — at the top — every time a room was left. It is put back to the
  top where the list itself changes: another account, another space.
* **One way of naming who wrote the preview** (`roomPreview()`): "You: " for
  our own message, the sender's localpart and a colon in a room of several,
  nothing in a direct chat, where it can only be the other person, and
  "Invitation" for a room not joined yet. It used to be the localpart in one
  place, the whole user ID and a dot in another and nothing in a third.
* **A sticker has a preview**: "Sticker: " and what it says it shows, or
  "Sticker". The core's `latest_preview()` knew text and polls and drew a
  blank line for a sticker.
* **A direct chat that shares its name with another room** has the other
  person's user ID beside the name.
* **The account switcher** shows each account's display name and picture
  over its user ID. `FfiSessionInfo` gained `avatar_url`; the name is the one
  `AccountNames` keeps for the notifications.
* **Removing somebody from the room closes their profile sheet.** It stayed
  open, still listing the room as shared.

## Fixes from the third pass, 23 December 2026

* **Back closes the search** (C9). With a query typed and the keyboard put
  away, Back left the application. `SidebarScreen` has a `BackHandler` while
  the search is open that closes it and clears the query.
* **"No results"** where a query matches no room, in place of an empty page.
  Counted over the sections the list shows, so a query that only matches a
  room in a section it does not draw says the same.

## Fixes from the fourth pass, 23 December 2026

**The second line of a room whose newest message was edited was blank.** The
SDK's latest event is then the edit, which the facade's `latest_preview()`
read as no message at all. The line is made by the core now, in
`commune-core/src/session/room/latest_message.rs`: `Room::latest_message()`
reads a message, an edit, a sticker or a poll in either form. For an edit it
gives the new words under the _message's_ ID, so the notifier does not take
an edit for a new message. A blank line after the newest message was removed
was the same bug: what was newest after that was an edited one.

Two things need the store, and `Room::refresh_latest_message()` looks them up
and keeps them with the room, because the list is put together without
waiting for anything:

* When an edited message was sent. The row shows that time, not the edit's.
* The newest poll in its stable form, which the SDK's latest event looks past
  altogether. It is only found among the events this device has stored.

`watch_latest_messages()` in the facade does the looking: once for every room
when the list starts, and for a room whenever its stored events change. The
desktop's list has no second line and uses none of this.

**The badge says the same before and after a restart.** The core's
`Room::is_read` goes by the room's own timeline once that timeline was opened
and by the homeserver's count until then. That count includes the replies in
threads (the sync filter does not ask for `unread_thread_notifications`), so
opening a room with unread threads took its badge away and the next start
brought it back.

* On Android the homeserver's count now has the last word:
  `FfiRoom::is_read` is false while there is any, and `notification_count` is
  that count. A room whose threads are unread stays bold with a badge until
  they were read, after opening it as after a restart. When a room is opened
  the badge falls when the receipt has come back with a sync, a moment later
  than it used to.
* **The desktop does otherwise, and was left alone.** It loads the timeline of
  every room, so there a room with nothing unread but threads is read, before
  and after a restart alike. Android cannot do that without loading every
  room's timeline too. The two are each consistent and not the same.
* Opening a room still reads its own timeline and no thread.
* _Mark as Read_ in the row's menu reads the threads as well
  (`mark_room_and_threads_read()`), by a receipt that names no thread, on the
  newest event known. With the badge counting threads, an entry that left them
  would have looked broken.
* `watch_room()` watches the homeserver's counts, since the core's own count
  does not move for a thread.

## Not done

* The room list's time does not tick over at midnight on its own.
* The preview names a sender by localpart, not display name.
* Favorites are in activity order, not `m.tag` order.
* Forgetting a room that was left is not offered; the core's `Room::forget`
  has no facade function.
* Marking a room as a direct chat, or not one, is not offered.
* The Forward picker did not get the share picker's sorting and filter.
* A room opened from a space does not come back to the space.
* The member list does not ask the homeserver for presence; it shows what
  sync has delivered.

## Rebase guide

All of this is in `android-kotlin/` and `commune-core/src/facade.rs`, neither
of which upstream has. Inside the fork: the facade block is contiguous and
self-contained; the four struct fields are filled where their structs are
built (`From<&Room> for FfiRoom`, `space_children`, `explore_rooms`); and the
`CommuneState.kt` hunks are around `openSpace`, `joinExploreRoom` and
`declineInvite`. `core/commune_core.kt` is generated — regenerate it, never
merge it.
