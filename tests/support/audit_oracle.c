/* Standalone differential-test oracle for auditing inih-rs against
   upstream/ini.c across configurations, entry points, and handler behaviours.

   Modes (argv[1]):
     dump           parse stdin via ini_parse_file() (rejecting handler)
     dump_ok        parse stdin via ini_parse_file() (always-accept handler)
     dumpstr        parse stdin via ini_parse_string_length() (rejecting)
     dumpstr_ok     parse stdin via ini_parse_string_length() (always-accept)
     file PATH      parse PATH via ini_parse() (rejecting)
     file_ok PATH   parse PATH via ini_parse() (always-accept)
     dumpmany       length-framed cases via ini_parse_string_length() (rejecting)
     dumpmany_ok    length-framed cases via ini_parse_string_length() (always-accept)
     dumpmanyfile   length-framed cases via ini_parse_file()/fmemopen() (rejecting)
     dumpmanyfile_ok length-framed cases via ini_parse_file()/fmemopen() (always-accept)
     cookie_err     serve stdin bytes through a stream then return EIO

   Event format:  E <hexstring> <hexstring> <hexstring> <lineno>
   hexstring:     "-" for NULL, else "<len>:<lowercase hex>"
   Result format: R <code>
*/

#define _GNU_SOURCE

#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "../../upstream/ini.h"

static int g_reject = 1;

static void put_str(const char* s)
{
    size_t i;
    if (!s) {
        fputs("-", stdout);
        return;
    }
    printf("%zu:", strlen(s));
    for (i = 0; s[i]; i++) {
        printf("%02x", (unsigned)(unsigned char)s[i]);
    }
}

static int audit_handler(void* user, const char* section, const char* name,
                         const char* value, int lineno)
{
    (void)user;
    fputs("E ", stdout);
    put_str(section);
    fputc(' ', stdout);
    put_str(name);
    fputc(' ', stdout);
    put_str(value);
    printf(" %d\n", lineno);

    if (g_reject) {
        if ((value && strcmp(value, "REJECT") == 0) ||
            (name && strcmp(name, "REJECT_NAME") == 0) ||
            (section && strcmp(section, "REJECT_SEC") == 0)) {
            return 0;
        }
    }
    return 1;
}

static char* read_all(size_t* out_len)
{
    size_t cap = 4096;
    size_t len = 0;
    char* buf = (char*)malloc(cap);

    if (!buf) {
        return NULL;
    }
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
        if (n == 0) {
            break;
        }
        len += n;
    }
    *out_len = len;
    return buf;
}

struct cookie_state {
    const char* data;
    size_t len;
    size_t pos;
};

static ssize_t cookie_read(void* cookie, char* buf, size_t size)
{
    struct cookie_state* st = (struct cookie_state*)cookie;
    if (st->pos < st->len) {
        size_t remain = st->len - st->pos;
        size_t take = remain < size ? remain : size;
        memcpy(buf, st->data + st->pos, take);
        st->pos += take;
        return (ssize_t)take;
    }
    errno = EIO;
    return -1;
}

static int run_dumpmany(int use_file)
{
    size_t len = 0;
    char* buf = read_all(&len);
    size_t pos = 0;
    int index = 0;

    if (!buf) {
        return 3;
    }
    while (pos < len) {
        size_t n = 0;
        int code;
        while (pos < len && buf[pos] >= '0' && buf[pos] <= '9') {
            n = n * 10 + (size_t)(buf[pos] - '0');
            pos++;
        }
        if (pos < len && buf[pos] == '\n') {
            pos++;
        }
        if (n > len - pos) {
            fprintf(stderr, "truncated frame in dumpmany\n");
            free(buf);
            return 4;
        }
        printf("C %d\n", index++);
        if (use_file) {
            FILE* fp = n > 0 ? fmemopen(buf + pos, n, "rb") : fopen("/dev/null", "rb");
            if (!fp) {
                fprintf(stderr, "failed to open memory stream for case %d\n", index - 1);
                free(buf);
                return 3;
            }
            code = ini_parse_file(fp, audit_handler, NULL);
            fclose(fp);
        } else {
            code = ini_parse_string_length(buf + pos, n, audit_handler, NULL);
        }
        printf("R %d\n", code);
        pos += n;
    }
    free(buf);
    return 0;
}

int main(int argc, char* argv[])
{
    const char* mode = argc > 1 ? argv[1] : "dump";

    if (strcmp(mode, "dump") == 0 || strcmp(mode, "dump_ok") == 0) {
        g_reject = strcmp(mode, "dump") == 0;
        printf("R %d\n", ini_parse_file(stdin, audit_handler, NULL));
        return 0;
    }
    if (strcmp(mode, "dumpstr") == 0 || strcmp(mode, "dumpstr_ok") == 0) {
        size_t len = 0;
        char* buf;
        int code;
        g_reject = strcmp(mode, "dumpstr") == 0;
        buf = read_all(&len);
        if (!buf) {
            return 3;
        }
        code = ini_parse_string_length(buf, len, audit_handler, NULL);
        printf("R %d\n", code);
        free(buf);
        return 0;
    }
    if (strcmp(mode, "file") == 0 || strcmp(mode, "file_ok") == 0) {
        if (argc < 3) {
            fprintf(stderr, "missing path argument\n");
            return 2;
        }
        g_reject = strcmp(mode, "file") == 0;
        printf("R %d\n", ini_parse(argv[2], audit_handler, NULL));
        return 0;
    }
    if (strcmp(mode, "dumpmany") == 0 || strcmp(mode, "dumpmany_ok") == 0) {
        g_reject = strcmp(mode, "dumpmany") == 0;
        return run_dumpmany(0);
    }
    if (strcmp(mode, "dumpmanyfile") == 0 || strcmp(mode, "dumpmanyfile_ok") == 0) {
        g_reject = strcmp(mode, "dumpmanyfile") == 0;
        return run_dumpmany(1);
    }
    if (strcmp(mode, "cookie_err") == 0) {
        size_t len = 0;
        char* buf = read_all(&len);
        struct cookie_state st;
        cookie_io_functions_t fns;
        FILE* fp;
        int code;
        if (!buf) {
            return 3;
        }
        g_reject = 1;
        st.data = buf;
        st.len = len;
        st.pos = 0;
        memset(&fns, 0, sizeof(fns));
        fns.read = cookie_read;
        fp = fopencookie(&st, "r", fns);
        if (!fp) {
            fprintf(stderr, "fopencookie failed\n");
            free(buf);
            return 3;
        }
        code = ini_parse_file(fp, audit_handler, NULL);
        fclose(fp);
        free(buf);
        printf("R %d\n", code);
        return 0;
    }

    fprintf(stderr, "unknown mode: %s\n", mode);
    return 2;
}
