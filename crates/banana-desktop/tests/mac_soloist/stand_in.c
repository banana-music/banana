// The Soloist of the tests in mac_soloist.rs. `--version` answers as Soloist does. With a word and a file it does what the word
// says, and writes into the file what it was given and what it sees, so a file that is not there means that it never ran.
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

extern char **environ;

int main(int count, char **args) {
    if (count == 2 && !strcmp(args[1], "--version")) {
        puts("soloist 2.1.1.16 build 1797762660 (20261220) (g0123456789) (macos/aarch64)");
        return 0;
    }
    if (count < 3)
        return 64;
    // Before it opens one itself.
    char open_files[256];
    for (int file = 0; file < 256; file++)
        open_files[file] = fcntl(file, F_GETFD) != -1;
    char made[1024], folder[1024], line[8192];
    snprintf(made, sizeof made, "%s.new", args[2]);
    FILE *about = fopen(made, "w");
    if (!about)
        return 65;
    fprintf(about, "number=%d\nparent=%d\n", getpid(), getppid());
    fprintf(about, "folder=%s\n", getcwd(folder, sizeof folder));
    for (int file = 0; file < 256; file++)
        if (open_files[file])
            fprintf(about, "file=%d\n", file);
    for (int i = 1; i < count; i++)
        fprintf(about, "argument=%s\n", args[i]);
    for (char **name = environ; *name; name++)
        fprintf(about, "environment=%s\n", *name);
    if (!strcmp(args[1], "read")) {
        while (fgets(line, sizeof line, stdin))
            fprintf(about, "input=%s", line);
        fprintf(about, "input ended\n");
    }
    fclose(about);
    // As a program that macOS still checks: it was opened, and nobody has heard of it yet.
    if (!strcmp(args[1], "late"))
        usleep(500000);
    rename(made, args[2]);
    if (!strcmp(args[1], "end"))
        return atoi(args[3]);
    if (!strcmp(args[1], "talk"))
        puts("the name of an account");
    if (!strcmp(args[1], "quiet"))
        fclose(stderr);
    if (!strcmp(args[1], "stay") || !strcmp(args[1], "quiet"))
        sleep(120);
    return 0;
}
