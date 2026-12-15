/* The reader core's C interface (core/src/ffi.rs). Used by the Apple apps (Swift), Windows
 * (C# P/Invoke) and Linux. Android uses the JNI functions in core/src/jni.rs instead.
 *
 * Strings in: UTF-8, NUL-terminated. Strings and buffers out: owned by the caller; free them
 * with rc_string_free / rc_bytes_free. A book handle may be used from any thread and is freed
 * once with rc_book_free. */
#ifndef READER_CORE_H
#define READER_CORE_H

#include <stddef.h>
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct RcBook RcBook;

typedef struct RcBytes {
    uint8_t *data; /* NULL: not found (see rc_last_error) */
    size_t len;
    char *mime;    /* media type; freed with the buffer */
} RcBytes;

/* The last error on this thread, or NULL. Valid until the next call on this thread. */
const char *rc_last_error(void);
/* The core's version (static). */
const char *rc_version(void);

/* Open the EPUB at path. origin is where the web view loads the book from, e.g.
 * "https://book.local" or "readerbook://book". NULL on failure. */
RcBook *rc_book_open(const char *path, const char *origin);
void rc_book_free(RcBook *book);

/* Title, authors, language, direction, reading order and contents as JSON. */
char *rc_book_metadata_json(const RcBook *book);

/* The response to a web view request for the URL path `path`. */
RcBytes rc_book_resource(const RcBook *book, const char *path);

/* Make an EPUB from a text document: line 1 title, line 2 author, then one paragraph per
 * line; a line starting with U+001E starts a chapter (its title follows). `id` names the
 * source. Free with rc_bytes_free; empty means failed (rc_last_error). */
RcBytes rc_epub_from_text(const char *doc, const char *id);

/* Search the whole book: JSON for reader.searchResults ({"query","hits":[...],"more"}).
 * Slow for long books: call it off the main thread. Free with rc_string_free. */
char *rc_book_search(const RcBook *book, const char *query);

/* Updates outside app stores: check a release's update.txt (len bytes) and its hex signature
 * against the built-in key. Answers JSON with "status": available (version, url, sha256),
 * current, off (no key in this build) or invalid (message). Free with rc_string_free. */
char *rc_update_check(const uint8_t *text, size_t len, const char *sig, const char *current, const char *file);
/* Whether this build can update itself (a signing key is built in). */
bool rc_update_enabled(void);

/* The library's details for a book file, kept in cache_dir so later launches don't open the book:
   {"title","authors":[...],"identifier","language","cover":bool,"ok":bool,"thumb":"<where to keep
   its cover picture>"}. Free with rc_string_free. */
char *rc_shelf_info(const char *cache_dir, const char *path);
/* Dictionaries the person adds (StarDict), kept in dir. rc_dict_install adds the files or
   archives in paths (one path a line): {"added":[names],"failed":[{"file","reason"}]}.
   rc_dict_lookup: JSON for the page's reader.lookupResults. Free both with rc_string_free.
   rc_dict_remove: 1 when the dictionary was removed. */
char *rc_dict_install(const char *dir, const char *paths);
char *rc_dict_lookup(const char *dir, const char *word);
int rc_dict_remove(const char *dir, const char *id);
/* The library in series order. books: [{"id","title","series","index"}]; choices: the person's
   earlier answers {"combine":{spelling:shown},"apart":[key]}. Answers {"order":[ids],
   "labels":{id:"Discworld · 3"},"suggestion":{"key","names":[...],"into"}|null}. Free with
   rc_string_free. */
char *rc_series_plan(const char *books, const char *choices);
/* Time left: this device's reading speed ("wpm|turns"), learnt from page turns while the
   status line is asked for. Keep it between launches: rc_pace_get (free with rc_string_free)
   when the reader closes, rc_pace_set at launch. Never sent anywhere. */
char *rc_pace_get(void);
void rc_pace_set(const char *pace);
/* Whether a downloaded file has the expected SHA-256 (hex). */
bool rc_update_file_matches(const char *path, const char *sha256);

/* "font_size=19;line_height=1.5;margin=24;max_line=70;theme=paper|sepia|night;justify=1;hyphenate=1" */
void rc_book_set_settings(const RcBook *book, const char *settings);

/* How far through the whole book a place is, 0 to 1. */
double rc_book_total_progression(const RcBook *book, uint32_t spine_index, double progression);

/* The status line for a place, as JSON {"chapter":...,"status":"Page 4 of 54 · 27%"}.
   page counts from 0 within the chapter; progression is how far into the chapter, 0 to 1.
   Free with rc_string_free. */
char *rc_book_status_json(const RcBook *book, uint32_t spine_index, int64_t page, int64_t pages, double progression);

/* All themes with their names and colours, as JSON. Free with rc_string_free. */
char *rc_themes_json(void);

/// The app's looks (Paper, Night, Nordic, Glass) with their colours, as JSON.
char *rc_looks_json(void);

/* ---- Sync (docs/SYNC.md) ----
   A sync handle may be used from several threads. rc_sync_run_* block: call them on a
   background thread. Outcomes are JSON:
   {"ok":true,"read":1,"written":2,"waiting":0,"newerApp":false,"devices":2} or
   {"ok":false,"error":"libraryChanged"|"storage"|"address","message":"..."}. */
typedef struct Session RcSync;
typedef struct RcHttpResponse RcHttpResponse;

/* Opens the sync state kept at state_path, or starts one for device (a random lowercase UUID
   made once). Null on failure. Free with rc_sync_free. */
RcSync *rc_sync_open(const char *state_path, const char *device);
void rc_sync_free(RcSync *sync);
/* Set a value (null value: delete). time_ms: when the user made the change. */
void rc_sync_set(const RcSync *sync, const char *key, const char *value, uint64_t time_ms);
/* A value the app had before sync was on; never replaces a newer one. time_ms 0 if unknown. */
void rc_sync_import(const RcSync *sync, const char *key, const char *value, uint64_t time_ms);
/* The value or null. Free with rc_string_free. */
char *rc_sync_get(const RcSync *sync, const char *key);
/* After "libraryChanged", when the user chooses to sync with the folder as it is now. */
void rc_sync_join_library(const RcSync *sync);
/* Device list: name this device by its kind ("iPhone", "Mac"), never the person's own device
   name; list the devices sharing the library, this one first:
   [{"name":"Mac","last":<ms>,"ago":"2 h ago","self":false},...]. Free with rc_string_free. */
void rc_sync_name_device(const RcSync *sync, const char *kind, uint64_t now_ms);
char *rc_sync_devices_json(const RcSync *sync, uint64_t now_ms);
/* The key for a book's position. Free with rc_string_free. */
char *rc_sync_book_key(const char *identifier, const char *file_name);
/* Sync through a folder on this computer. Free the result with rc_string_free. */
char *rc_sync_run_folder(const RcSync *sync, const char *folder, uint64_t now_ms);
/* Sends one request with the platform's HTTP stack, calls rc_http_respond, then returns 0;
   returns non-zero if the server couldn't be reached. headers are "Name: value\n" lines. */
typedef int32_t (*RcHttpSend)(void *ctx, const char *method, const char *url, const char *headers,
                              const uint8_t *body, size_t body_len, RcHttpResponse *response);
void rc_http_respond(RcHttpResponse *response, uint16_t status, const uint8_t *body, size_t body_len);
/* Sync with a WebDAV server (https only). Free the result with rc_string_free. */
char *rc_sync_run_webdav(const RcSync *sync, const char *url, const char *user, const char *password,
                         uint64_t now_ms, RcHttpSend send, void *ctx);

/// The providers people can pick for WebDAV, as JSON:
/// [{"id","name","needsServer","userLabel","help","documented"}].
char *rc_sync_presets_json(void);

/// The WebDAV address for a preset: {"ok":true,"address":"…"} or {"ok":false,"message":"…"}.
char *rc_sync_preset_address(const char *id, const char *server, const char *user);

/// Cloud folders found on this computer: [{"provider","name","root","path"}]; "path" is the
/// "Reader" folder inside "root" that sync would use.
char *rc_sync_find_folders(void);

/// Tests a place before it is saved: {"ok":true,"createOnly":bool} or {"ok":false,"message":"…"}.
/// Writes and removes one test file in this device's own folder. Blocks; call off the main thread.
char *rc_sync_check_folder(const RcSync *sync, const char *folder);
char *rc_sync_check_webdav(const RcSync *sync, const char *url, const char *user, const char *password, RcHttpSend send, void *ctx);

/* Reading time, goals and rhythm (docs/READING-GOALS.md). Goals are set with rc_sync_set on the
   goal/... keys. date is the local yyyy-mm-dd, hour the local hour (0-23). */
void rc_reading_record(const RcSync *sync, const char *date, uint32_t hour, const char *book, uint64_t seconds, uint64_t now_ms);
void rc_reading_record_manual(const RcSync *sync, const char *date, const char *book, uint64_t seconds, uint64_t now_ms);
/* JSON summary, or NULL for a bad date. Free with rc_string_free. */
char *rc_reading_summary(const RcSync *sync, const char *date, uint32_t hour);
void rc_reading_delete_history(const RcSync *sync, uint64_t now_ms);

/* Highlights, notes and bookmarks (docs/ANNOTATIONS.md). Pass every {"type":"annotations",...}
   message from the reader script here as it is, with the book's sync key and the chapter shown,
   and hand the answer to the page: reader.annotations(<answer>). Also call it with
   {"op":"list"} once the chapter is ready. book may be NULL. Free with rc_string_free. */
char *rc_annotations(const RcSync *sync, const RcBook *book, const char *book_key, uint32_t spine, const char *message, uint64_t now_ms);

void rc_bytes_free(RcBytes bytes);
void rc_string_free(char *s);

#ifdef __cplusplus
}
#endif

#endif
