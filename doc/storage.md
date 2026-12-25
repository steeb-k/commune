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
cleanup from then on. The media store is then compacted, since deleted rows
do not shrink a SQLite file. What is waiting to be sent is exempt from the
policy and stays. Nothing is lost: every file is fetched again when it is
next looked at. On the hidden desktop's account this took the total from
184.0 MB to 49.5 MB, and a picture opened afterwards came back.

**Compact the databases** (`compact_stores()`, the SDK's
`optimize_stores()`). Each of the state store, the event cache and the media
store writes a compacted copy of itself and swaps it in (`VACUUM INTO`, new
in 0.21; the older `VACUUM` built its copy in memory). It needs free room
about the size of the store and holds the store while it runs, so it is a
button behind a dialog that says so, and never done at start. The crypto
store is not compacted: the SDK does not offer it. On the same account it
took 49.5 MB to 44.3 MB, and the room opened afterwards loaded.

The SDK marks `optimize_stores()` "do not use in production" in a comment
that predates the rewrite to `VACUUM INTO`. It is used here on the strength
of the two runs above and one on a fresh probe account, and
`doc/eyeball-tests.md` asks for it on a real one.

One job at a time: while one of the three runs, the other buttons do
nothing.

## Files

| File | What |
| --- | --- |
| `commune-core/src/session/storage.rs` | `StorageUsage`, `measure_storage()`, `empty_media_cache()`, `compact_stores()` and the `Session` methods over them |
| `commune-core/src/facade.rs` | `storage_usage()`, `clear_media_cache()`, `compact_stores()`, `FfiStorageUsage` |
| `commune-core/examples/search_backfill_probe.rs` | The `storage`, `storage clear-media`, `storage compact` mode |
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
* `convert_to_incremental_auto_vacuum`, which would let the files shrink as
  rows are deleted without a compaction.
