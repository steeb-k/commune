# Mutual rooms — downstream implementation notes

The "Shared Rooms" section on a user's profile page: the rooms both accounts
are joined to, from `GET /_matrix/client/v1/mutual_rooms`. The endpoint
started as MSC2666 and became stable in spec v1.19. Built in round 6 of
`doc/gap-closing-plan.md`, 26 August 2026.

## The request is spelled out by hand

The ruma pinned then (`db24422`) only knew the unstable MSC2666 path, and its
`#[request]`/`#[response]` proc-macros panic when expanded outside ruma's own
tree ("Failed to parse Cargo.toml"), so defining the stable endpoint the
polite way is off the table at this pin. Hand-implementing `OutgoingRequest`
against this pin's path-builder machinery was the other option considered and
rejected as more code than the endpoint deserves.

Instead `src/utils/matrix/mutual_rooms.rs` builds the request over the SDK's
own reqwest client (`client.http_client()`, `client.access_token()`): the
stable path first, then the `uk.half-shot.msc2666` unstable path when the
stable one 404s — a homeserver that has not caught up to v1.19 still answers
the old name. Any other failure, and a server that knows neither path,
returns `None`, which the page reads as "do not draw the section": the
endpoint is recent, and its absence should look like nothing rather than an
error. Pagination is followed up to five pages; a pair sharing more rooms
than that is not going to read the whole list anyway.

When ruma's pin gains the stable endpoint, delete this file and use it.

**It has, and the file stays — looked at on 23 December 2026**, when the pins
moved to `matrix-sdk-0.21.0` and ruma 0.18.0. ruma now has
`membership::get_mutual_rooms::v1` and the SDK has
`Client::get_mutual_rooms()`. But the SDK sends that request only to a
homeserver that advertises Matrix 1.19 or the
`uk.half-shot.msc2666.query_mutual_rooms.stable` feature, and answers with an
error to anything else without asking; it never tries the unstable path. The
code here asks and takes the 404, so it also works against a homeserver that
only has the unstable name or advertises nothing. Swapping it in would lose
the section on those servers to save sixty lines. (The file is the core's
`commune-core/src/matrix/mutual_rooms.rs` now; its one change for the new SDK
is `http_client().raw()`, since `Client::http_client()` hands out the SDK's
own wrapper.)

## The section

`src/components/user_page.rs`/`.blp` gain a "Shared Rooms" box between the
identity rows and the direct-chat button. It is loaded when the page is set
to a user other than our own (the endpoint 400s on the asking account's own
ID, per spec), guarded by a generation counter so a stale answer for the
previous user cannot draw on the next one. Only rooms the session can
resolve through `room_list().get()` are drawn — the server can name a room
the local store has not caught up with — each as an `ActionRow` with the
room's avatar; activating one selects the room and closes the profile
window. The rows and the room list are kept in index order rather than
stashing IDs on the row widgets.

The row's title is the room's name and is not markup. It is set after
`use-markup` is turned off, in two calls: handed to the row's builder
together, the title was applied first and a room called "Files & Audio" was
a warning in the log (`doc/guardrails.md`, "A name is not markup").

## On Android

Built 22 December 2026; `android-rooms.md` has the round. The facade's
`mutual_rooms(user_id)` calls the same `fetch_mutual_rooms` and keeps only
the rooms `room_list().get()` resolves, returning `None` where the
application's page draws nothing. The member profile sheet
(`MemberProfileSheet` in `ui/MembersScreen.kt`) draws a Shared Rooms group
between the Message button and the actions when the answer has rooms in it,
never for our own user, and a row opens its room. The answer is read once
per opening of the sheet; a failure and an empty list both draw nothing.

## Rebase guide

* `mutual_rooms.rs` is new, self-contained, and touches no upstream code.
* The `user_page` changes are additive: two template children, two fields,
  three methods. If upstream reworks the profile page, the section rides
  along; the one ordering constraint is that `load_mutual_rooms` runs when
  the user is (re)set.
