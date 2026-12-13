/* The reader core's C interface (core/src/ffi.rs). Used by the Apple apps (Swift), Windows
 * (C# P/Invoke) and Linux. Android uses the JNI functions in core/src/jni.rs instead.
 *
 * Strings in: UTF-8, NUL-terminated. Strings and buffers out: owned by the caller; free them
 * with rc_string_free / rc_bytes_free. A book handle may be used from any thread and is freed
 * once with rc_book_free. */
#ifndef READER_CORE_H
#define READER_CORE_H

#include <stddef.h>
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

void rc_bytes_free(RcBytes bytes);
void rc_string_free(char *s);

#ifdef __cplusplus
}
#endif

#endif
