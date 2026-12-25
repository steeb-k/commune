# Storage — downstream implementation notes

Item 7 of `doc/sdk-0.21-plan.md`, built 25 December 2026: what the account
takes on the device, broken down, and two ways of giving room back. This is
the storage settings page that `doc/gap-closing-plan.md` and
`doc/guardrails.md` deferred whole rather than ship as a stub.

## Where it shows

* **Desktop:** Account Settings ▸ General ▸ **Storage**, one expander row,
  "Used on This Device".
* **Android:** Settings ▸ **Storage** — the application's page, not the
  account's, because it is about this device (`doc/android-settings.md`).

**Nothing is measured until it is asked for.** The desktop measures when the
row is opened and the phone when _Measure_ is pressed, because the media
numbers come from reading every message kept on the device. On the test
account, with a 43 MB event cache, the rows were filled within the six
seconds the test waited; it was not timed more closely than that.

## What is measured

`Session::storage_usage()` in `commune-core/src/session/storage.rs`:

| Row | Where from |
| --- | --- |
| Used on This Device | Every file under the session's data and cache folders, added up |
| Cached Media | The media store's file |
| Messages | The event cache's file: what the timelines and the search sweep have kept |
| Search Index | The index's folder. No row where there is no index kept (Windows) |
| Rooms and Account | The state store's file |
| Encryption Keys | The crypto store's file |
| Everything Else (desktop) | The total less the five above: logs, settings, write-ahead files |
| In the Messages Kept Here | `Client::media_metrics()`: how many pictures, videos, audio and files are among the kept messages, and how many bytes of each are cached |

The last row is a different measure from the ones above it and **does not
add up to Cached Media**. It counts messages the device has kept, a file
once however many messages carry it, and it leaves out what is cached
without a kept message — avatars, thumbnails of rooms that were only
previewed, link-preview pictures. It is not what the rooms hold on the
homeserver either: a room's older pictures that this device never paged
back to are not in it.

## Giving room back

**Clear the cached media** (`clear_media_cache()`). The SDK has no call that
empties the cache, so the retention policy is set to a cache that may hold
nothing, the cleanup is run, and the policy is put back — whether or not the
cleanup worked, because a policy left at zero would empty the cache at every
cleanup from then on. The cleanup gives the room back to the filesystem
itself, with an incremental vacuum. What is waiting to be sent is exempt
from the policy and stays. Nothing is lost: every file is fetched again when
it is next looked at. On the hidden desktop's account the media store went
from 2.2 MB to 41 kB, and before the compaction below was taken out, with a
fuller cache, the total from 184.0 MB to 49.5 MB.

### No compaction

There was a second button for a day, **Compact the Databases**, over the
SDK's `Client::optimize_stores()`, and Clear ended with the media store's
`optimize()`. Both carry the same line upstream — "this was added to check
if SQLite fragmentation was the source of performance issues, **DO NOT use
in production**" — and the user's rule on 25 December 2026 was that nothing
so marked is shipped. Both calls are gone, from the core, the facade, the
probe and the two settings pages.

What replaces them is the route the SDK does support. A database it creates
now is in SQLite's incremental auto-vacuum mode, and its own cleanups — the
media cache's above all — end with an incremental vacuum that returns the
freed pages. A database from before that is converted when it is opened,
because `matrix/mod.rs` builds the stores with
`SqliteStoreConfig::convert_to_incremental_auto_vacuum(true)`. That is one
rewrite of each old database, at the first start after the update: it takes
a while for a large one, needs free room about its size, and is tried again
at the next start if it fails. The SDK asks that it only be switched on in a
process that can wait; both applications have one process.

Seen on the hidden desktop: two of the account's databases set back to no
auto-vacuum by hand were in incremental mode again after a start (`PRAGMA
auto_vacuum` 0, then 2). Not seen: how long the conversion takes on a real
account of several gigabytes.

One job at a time: while one of the two runs, the other button does
nothing.

## Files

| File | What |
| --- | --- |
| `commune-core/src/session/storage.rs` | `StorageUsage`, `measure_storage()`, `empty_media_cache()` and the `Session` methods over them |
| `commune-core/src/facade.rs` | `storage_usage()`, `clear_media_cache()`, `FfiStorageUsage` |
| `commune-core/examples/search_backfill_probe.rs` | The `storage` and `storage clear-media` mode |
| `src/account_settings/general_page/mod.{rs,blp}` | The Storage group |
| `android-kotlin/.../ui/AppSettingsScreen.kt`, `CommuneState.kt` | `StorageRows`, `measureStorage()` and the two jobs |

## Rebase guide

* The general page is upstream's; the group is the fork's and sits between
  Search and Privacy.
* If the SDK grows a call that empties the media cache, use it and drop the
  policy round trip.

## Not done

* A breakdown by room. `Room::media_metrics()` exists; nothing asks it.
* Deleting the kept messages or the search index. Both come back by
  themselves — the sweep in `doc/search.md` refills them — so the button
  would only buy room for an hour.
* Limits: a cap on the media cache, or an expiry. The SDK's policy has both
  and the application leaves them at the default.
* A way to shrink a database whose rows were deleted by something other
  than the SDK's own cleanups. See "No compaction" above.
