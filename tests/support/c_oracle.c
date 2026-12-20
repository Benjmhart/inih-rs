/* Differential-test oracle: the unmodified inih C parser (upstream/ini.c)
   behind a machine-readable dump so a test can compare it with the Rust port.

   Built by ../../build.rs once per inih configuration (feature "c-oracle").

   Modes (argv[1]):
     dump      parse stdin like ini_parse(file); print events + "R <code>"
     dumpstr   parse all of stdin like ini_parse_string_length()
     dumpmany  parse length-framed cases from stdin (decimal length, '\n', bytes)
     count     parse all of stdin, print only "R <code> <count>"
     bench     parse all of stdin five times, print the best ns per parse
     file PATH parse PATH like ini_parse() and print "R <code>"

   bench uses a handler with the same work as the Rust benchmark handler
   (count events and add the section/name lengths), timed with
   clock_gettime(CLOCK_MONOTONIC) at nanosecond resolution, best of 5.

   Event format:  E <hexstring> <hexstring> <hexstring> <lineno>
   hexstring:     "-" for a NULL pointer, else "<len>:<lowercase hex>"
   Result format: R <code>
*/

#define _POSIX_C_SOURCE 200809L

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

#include "../../upstream/ini.h"

static int g_print = 1;
static long g_count = 0;
static long g_bytes = 0;

static void put_str(const char* s)
{
    size_t i;
    if (!s) {
        fputs("-", stdout);
        return;
    }
    printf("%zu:", strlen(s));
    for (i = 0; s[i]; i++)
        printf("%02x", (unsigned)(unsigned char)s[i]);
}

static int handler(void* user, const char* section, const char* name,
                   const char* value, int lineno)
{
    (void)user;
    g_count++;
    if (g_print) {
        fputs("E ", stdout);
        put_str(section);
        fputc(' ', stdout);
        put_str(name);
        fputc(' ', stdout);
        put_str(value);
        printf(" %d\n", lineno);
    }
    /* Let the tests drive the handler-error path too. */
    if (value && strcmp(value, "REJECT") == 0)
        return 0;
    return 1;
}

/* Bench handler: same work as the Rust benchmark closure (count events and
   sum the section/name byte lengths), with no strcmp on the value. */
static int bench_handler(void* user, const char* section, const char* name,
                         const char* value, int lineno)
{
    (void)user;
    (void)value;
    (void)lineno;
    g_count++;
    g_bytes += (long)strlen(section) + (name ? (long)strlen(name) : 0);
    return 1;
}

static char* read_all(size_t* out_len)
{
    size_t cap = 4096, len = 0;
    char* buf = (char*)malloc(cap);

    if (!buf)
        return NULL;
    for (;;) {
        size_t n;
        if (len == cap) {
            char* bigger = (char*)realloc(buf, cap * 2);
            if (!bigger) {
                free(buf);
                return NULL;
            }
            buf = bigger;
            cap *= 2;
        }
        n = fread(buf + len, 1, cap - len, stdin);
        if (n == 0)
            break;
        len += n;
    }
    *out_len = len;
    return buf;
}

int main(int argc, char* argv[])
{
    const char* mode = argc > 1 ? argv[1] : "dump";

    if (strcmp(mode, "file") == 0) {
        if (argc < 3)
            return 2;
        printf("R %d\n", ini_parse(argv[2], handler, NULL));
        return 0;
    }
    if (strcmp(mode, "dump") == 0) {
        printf("R %d\n", ini_parse_file(stdin, handler, NULL));
        return 0;
    }
    if (strcmp(mode, "dumpstr") == 0) {
        size_t len = 0;
        char* buf = read_all(&len);
        int code = ini_parse_string_length(buf, len, handler, NULL);
        printf("R %d\n", code);
        free(buf);
        return 0;
    }
    if (strcmp(mode, "dumpmany") == 0) {
        size_t len = 0;
        char* buf = read_all(&len);
        size_t pos = 0;
        int index = 0;
        while (pos < len) {
            size_t n = 0;
            while (pos < len && buf[pos] >= '0' && buf[pos] <= '9') {
                n = n * 10 + (size_t)(buf[pos] - '0');
                pos++;
            }
            if (pos < len && buf[pos] == '\n')
                pos++;
            if (n > len - pos)
                n = len - pos;
            printf("C %d\n", index++);
            printf("R %d\n", ini_parse_string_length(buf + pos, n, handler, NULL));
            pos += n;
        }
        free(buf);
        return 0;
    }
    if (strcmp(mode, "interact") == 0) {
        char line[64];
        setvbuf(stdout, NULL, _IOLBF, 0);
        while (fgets(line, sizeof(line), stdin)) {
            size_t n = (size_t)strtoul(line, NULL, 10);
            char* buf = (char*)malloc(n + 1);
            if (!buf)
                return 4;
            if (n > 0 && fread(buf, 1, n, stdin) != n) {
                free(buf);
                return 5;
            }
            buf[n] = '\0';
            printf("R %d\n", ini_parse_string_length(buf, n, handler, NULL));
            free(buf);
        }
        return 0;
    }
    if (strcmp(mode, "count") == 0) {
        size_t len = 0;
        char* buf = read_all(&len);
        int code;
        g_print = 0;
        g_count = 0;
        code = ini_parse_string_length(buf, len, handler, NULL);
        printf("R %d count=%ld\n", code, g_count);
        free(buf);
        return 0;
    }
    if (strcmp(mode, "bench") == 0) {
        size_t len = 0;
        char* buf = read_all(&len);
        double best_ns = 0.0;
        int code = 0, rep;
        g_print = 0;
        for (rep = 0; rep < 5; rep++) {
            struct timespec t0, t1;
            double ns;
            g_count = 0;
            g_bytes = 0;
            clock_gettime(CLOCK_MONOTONIC, &t0);
            code = ini_parse_string_length(buf, len, bench_handler, NULL);
            clock_gettime(CLOCK_MONOTONIC, &t1);
            ns = (double)(t1.tv_sec - t0.tv_sec) * 1e9
               + (double)(t1.tv_nsec - t0.tv_nsec);
            if (rep == 0 || ns < best_ns)
                best_ns = ns;
        }
        printf("R %d count=%ld ns=%.0f\n", code, g_count, best_ns);
        free(buf);
        return 0;
    }
    fprintf(stderr, "unknown mode: %s\n", mode);
    return 2;
}
