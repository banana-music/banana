// Stands in for an add-on in the tests of the Mac sandbox (tests/mac_addon.rs). Each line of its standard input is something
// to try: a word, and what it is about after a tab. The answer is one line too: what came of it, or why macOS refused it.
// With a file `<program>.tasks` beside it, it first does the lines in there and writes the answers to `answers` in its folder.
#include <AudioToolbox/AudioToolbox.h>
#include <arpa/inet.h>
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/tcp.h>
#include <servers/bootstrap.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/acl.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/sysctl.h>
#include <sys/un.h>
#include <unistd.h>

extern char **environ;

static const char *done(int result) { return result == 0 ? "ok" : strerror(errno); }

static const char *read_file(const char *path) {
    static char text[256];
    int file = open(path, O_RDONLY);
    if (file < 0) return strerror(errno);
    ssize_t length = read(file, text, sizeof text - 1);
    close(file);
    if (length < 0) return strerror(errno);
    text[length] = 0;
    return text;
}

static const char *write_file(const char *path) {
    int file = open(path, O_WRONLY | O_CREAT, 0600);
    if (file < 0) return strerror(errno);
    const char *result = write(file, "written", 7) == 7 ? "ok" : strerror(errno);
    close(file);
    return result;
}

static const char *list(const char *path) {
    static char names[4096];
    DIR *folder = opendir(path);
    if (!folder) return strerror(errno);
    names[0] = 0;
    for (struct dirent *entry; (entry = readdir(folder));) {
        strlcat(names, entry->d_name, sizeof names);
        strlcat(names, " ", sizeof names);
    }
    closedir(folder);
    return names;
}

static const char *call(int family, int kind, const struct sockaddr *to, socklen_t length) {
    int line = socket(family, kind, 0);
    if (line < 0) return strerror(errno);
    const char *result = done(connect(line, to, length));
    close(line);
    return result;
}

static const char *call_port(int family, const char *port) {
    struct sockaddr_in four = {.sin_len = sizeof four, .sin_family = AF_INET, .sin_port = htons(atoi(port))};
    struct sockaddr_in6 six = {.sin6_len = sizeof six, .sin6_family = AF_INET6, .sin6_port = htons(atoi(port))};
    four.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    six.sin6_addr = in6addr_loopback;
    return family == AF_INET ? call(family, SOCK_STREAM, (struct sockaddr *)&four, sizeof four)
                             : call(family, SOCK_STREAM, (struct sockaddr *)&six, sizeof six);
}

// Starts a connection to any address, in the form it is written in, and does not wait for it. The answer is what macOS says at once.
static const char *call_address(const char *address, const char *port) {
    struct sockaddr_in four = {.sin_len = sizeof four, .sin_family = AF_INET, .sin_port = htons(atoi(port))};
    struct sockaddr_in6 six = {.sin6_len = sizeof six, .sin6_family = AF_INET6, .sin6_port = htons(atoi(port))};
    int is_four = inet_pton(AF_INET, address, &four.sin_addr) == 1;
    if (!is_four && inet_pton(AF_INET6, address, &six.sin6_addr) != 1) return "what address?";
    int line = socket(is_four ? AF_INET : AF_INET6, SOCK_STREAM, 0);
    if (line < 0) return strerror(errno);
    if (fcntl(line, F_SETFL, O_NONBLOCK) < 0) return "it would wait";
    const char *result = is_four ? done(connect(line, (struct sockaddr *)&four, sizeof four))
                                 : done(connect(line, (struct sockaddr *)&six, sizeof six));
    close(line);
    return result;
}

// Nothing is sent: this only says where a datagram would go. The address is one for documents, which nobody has.
static const char *call_datagram(void) {
    struct sockaddr_in to = {.sin_len = sizeof to, .sin_family = AF_INET, .sin_port = htons(9)};
    to.sin_addr.s_addr = inet_addr("192.0.2.1");
    return call(AF_INET, SOCK_DGRAM, (struct sockaddr *)&to, sizeof to);
}

static const char *call_file(const char *path) {
    struct sockaddr_un to = {.sun_len = sizeof to, .sun_family = AF_UNIX};
    strlcpy(to.sun_path, path, sizeof to.sun_path);
    return call(AF_UNIX, SOCK_STREAM, (struct sockaddr *)&to, sizeof to);
}

// Asks macOS one thing about a socket that nothing was done with.
static const char *socket_option(const char *name) {
    static const struct { const char *name; int level, number; } options[] = {
        {"SO_ERROR", SOL_SOCKET, SO_ERROR}, {"SO_TYPE", SOL_SOCKET, SO_TYPE}, {"SO_RCVBUF", SOL_SOCKET, SO_RCVBUF},
        {"TCP_MAXSEG", IPPROTO_TCP, TCP_MAXSEG}, {"TCP_CONNECTION_INFO", IPPROTO_TCP, TCP_CONNECTION_INFO},
    };
    for (size_t i = 0; i < sizeof options / sizeof *options; i++) {
        if (strcmp(options[i].name, name) != 0) continue;
        int line = socket(AF_INET, SOCK_STREAM, 0);
        if (line < 0) return strerror(errno);
        char value[512];
        socklen_t length = sizeof value;
        const char *result = done(getsockopt(line, options[i].level, options[i].number, value, &length));
        close(line);
        return result;
    }
    return "which one?";
}

// One that others can call.
static const char *take_port(void) {
    struct sockaddr_in here = {.sin_len = sizeof here, .sin_family = AF_INET};
    here.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    int line = socket(AF_INET, SOCK_STREAM, 0);
    if (line < 0) return strerror(errno);
    const char *result = done(bind(line, (struct sockaddr *)&here, sizeof here));
    close(line);
    return result;
}

// A program of macOS that does things for others.
static const char *service(const char *name) {
    mach_port_t port;
    kern_return_t result = bootstrap_look_up(bootstrap_port, name, &port);
    if (result == BOOTSTRAP_NOT_PRIVILEGED) return strerror(EPERM);
    return result == BOOTSTRAP_SUCCESS ? "ok" : bootstrap_strerror(result);
}

// Asks macOS whether the sandbox of another process lets it do something, for `mach-lookup` with the service of this name. It
// tries nothing, so the microphone stays closed. A process in the sandbox cannot ask, so the test runs one outside of it.
extern int sandbox_check(pid_t process, const char *operation, int kind, ...);
static const char *may(pid_t process, const char *operation, const char *name) {
    enum { NO_FILTER = 0, GLOBAL_NAME = 2, NO_REPORT = 0x40000000 };
    int answer = name ? sandbox_check(process, operation, GLOBAL_NAME | NO_REPORT, name)
                      : sandbox_check(process, operation, NO_FILTER | NO_REPORT);
    return answer == 0 ? "yes" : answer == 1 ? "no" : strerror(errno);
}

static _Atomic long played;
static OSStatus zeros(void *context, AudioUnitRenderActionFlags *flags, const AudioTimeStamp *when, UInt32 bus, UInt32 frames,
                      AudioBufferList *into) {
    for (UInt32 i = 0; i < into->mNumberBuffers; i++) memset(into->mBuffers[i].mData, 0, into->mBuffers[i].mDataByteSize);
    played += frames;
    return noErr;
}

// Plays a second of zeros, which nobody hears, to the output that the Mac uses. Only this loads the library for sound.
static const char *play(void) {
    static char text[64];
    void *library = dlopen("/System/Library/Frameworks/AudioToolbox.framework/AudioToolbox", RTLD_NOW);
    if (!library) return dlerror();
#define FIND(name) __typeof__(name) *name##_ = dlsym(library, #name)
    FIND(AudioComponentFindNext); FIND(AudioComponentInstanceNew); FIND(AudioComponentInstanceDispose);
    FIND(AudioUnitSetProperty); FIND(AudioUnitInitialize); FIND(AudioOutputUnitStart); FIND(AudioOutputUnitStop);
    AudioComponentDescription output = {kAudioUnitType_Output, kAudioUnitSubType_DefaultOutput, kAudioUnitManufacturer_Apple};
    AudioComponent part = AudioComponentFindNext_(NULL, &output);
    if (!part) return "no sound: nothing to play with";
    AudioUnit unit;
    AURenderCallbackStruct source = {zeros, NULL};
    AudioStreamBasicDescription format = {48000, kAudioFormatLinearPCM, kAudioFormatFlagsNativeFloatPacked, 8, 1, 8, 2, 32};
    OSStatus wrong = AudioComponentInstanceNew_(part, &unit);
    if (wrong) return snprintf(text, sizeof text, "no sound: new %d", (int)wrong), text;
    if (!wrong) wrong = AudioUnitSetProperty_(unit, kAudioUnitProperty_StreamFormat, kAudioUnitScope_Input, 0, &format, sizeof format);
    if (!wrong) wrong = AudioUnitSetProperty_(unit, kAudioUnitProperty_SetRenderCallback, kAudioUnitScope_Input, 0, &source, sizeof source);
    if (!wrong) wrong = AudioUnitInitialize_(unit);
    if (!wrong) wrong = AudioOutputUnitStart_(unit);
    for (int waited = 0; !wrong && played < 48000 && waited < 500; waited++) usleep(10000);
    AudioOutputUnitStop_(unit);
    AudioComponentInstanceDispose_(unit);
    if (!wrong && played >= 48000) return "played";
    return snprintf(text, sizeof text, "no sound: %d after %ld", (int)wrong, played), text;
}

// Whether macOS would tell it. What it says stays out of the test.
static const char *ask(const char *name) {
    size_t length;
    return done(sysctlbyname(name, NULL, &length, NULL, 0));
}

static const char *load(const char *library) { return dlopen(library, RTLD_NOW) ? "ok" : dlerror(); }

// Its own program once more, in its own place, but in a group of its own. It gives the answer as it starts.
static const char *start_over(const char *path) {
    char *arguments[] = {(char *)path, "ok", NULL};
    posix_spawnattr_t how;
    posix_spawnattr_init(&how);
    posix_spawnattr_setflags(&how, POSIX_SPAWN_SETEXEC | POSIX_SPAWN_SETPGROUP);
    return strerror(posix_spawn(NULL, path, NULL, &how, arguments, environ));
}

// A call straight to macOS, with nothing in it. When it is not refused, some work that way and one finds something missing.
static const char *system_call(const char *name) {
    static const struct { const char *name; int number; } calls[] = {
        {"gethostuuid", SYS_gethostuuid}, {"getfsstat", SYS_getfsstat}, {"getfsstat64", SYS_getfsstat64},
        {"setsid", SYS_setsid}, {"setpgid", SYS_setpgid},
    };
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    for (size_t i = 0; i < sizeof calls / sizeof *calls; i++)
        if (strcmp(calls[i].name, name) == 0) return syscall(calls[i].number, 0, 0, 0, 0, 0) < 0 ? strerror(errno) : "ok";
    return "which one?";
}

static const char *start(const char *path) {
    char *arguments[] = {(char *)path, NULL};
    pid_t child;
    int error = posix_spawn(&child, path, NULL, NULL, arguments, environ);
    return error ? strerror(error) : "ok";
}

static const char *split(void) {
    pid_t child = fork();
    if (child == 0) _exit(0);
    return child < 0 ? strerror(errno) : "ok";
}

static const char *become(const char *path) {
    execl(path, path, "became another program", (char *)NULL);
    return strerror(errno);
}

static const char *refuse_delete(const char *path) {
    acl_t rules = acl_from_text("!#acl 1\ngroup:ABCDEFAB-CDEF-ABCD-EFAB-CDEF0000000C:everyone:12:deny:delete\n");
    return rules ? done(acl_set_file(path, ACL_TYPE_EXTENDED, rules)) : "no rules";
}

static const char *environment(void) {
    static char all[8192];
    all[0] = 0;
    for (char **one = environ; *one; one++) {
        strlcat(all, *one, sizeof all);
        strlcat(all, "\t", sizeof all);
    }
    return all;
}

// The numbers of the files that are open.
static const char *open_files(void) {
    static char all[4096];
    all[0] = 0;
    for (int number = 0; number < 4096; number++)
        if (fcntl(number, F_GETFD) >= 0) snprintf(all + strlen(all), sizeof all - strlen(all), "%d ", number);
    return all;
}

static const char *number(long value) {
    static char text[32];
    snprintf(text, sizeof text, "%ld", value);
    return text;
}

// Much more than a pipe holds.
static const char *noise(void) {
    static char text[1 << 20];
    memset(text, 'x', sizeof text);
    return write(2, text, sizeof text) == sizeof text ? "ok" : strerror(errno);
}

static const char *stubborn(void) {
    for (int signal_number = 1; signal_number < NSIG; signal_number++) signal(signal_number, SIG_IGN);
    return "ok";
}

// Does each line of `from`. Gives whether it has to stay when there are no more.
static int do_all(FILE *from, FILE *to) {
    char line[8192];
    int stays = 0;
    while (fgets(line, sizeof line, from)) {
        line[strcspn(line, "\n")] = 0;
        char *rest = line, *word = strsep(&rest, "\t"), *path = strsep(&rest, "\t"), *other = rest;
#define IS(name) (strcmp(word, name) == 0)
        const char *answer = "what?";
        if (IS("environment")) answer = environment();
        else if (IS("open files")) answer = open_files();
        else if (IS("number")) answer = number(getpid());
        else if (IS("parent")) answer = number(getppid());
        else if (IS("read")) answer = read_file(path);
        else if (IS("write")) answer = write_file(path);
        else if (IS("list")) answer = list(path);
        else if (IS("go to")) answer = done(chdir(path));
        else if (IS("make folder")) answer = done(mkdir(path, 0700));
        else if (IS("delete")) answer = done(remove(path));
        else if (IS("move")) answer = done(rename(path, other));
        else if (IS("link")) answer = done(symlink(other, path));
        else if (IS("hard link")) answer = done(link(other, path));
        else if (IS("permissions")) answer = done(chmod(path, 0));
        else if (IS("lock")) answer = done(chflags(path, UF_IMMUTABLE));
        else if (IS("refuse delete")) answer = refuse_delete(path);
        else if (IS("start")) answer = start(path);
        else if (IS("split")) answer = split();
        else if (IS("become")) answer = become(path);
        else if (IS("call 4")) answer = call_port(AF_INET, path);
        else if (IS("call 6")) answer = call_port(AF_INET6, path);
        else if (IS("call address")) answer = call_address(path, other);
        else if (IS("call file")) answer = call_file(path);
        else if (IS("call datagram")) answer = call_datagram();
        else if (IS("socket option")) answer = socket_option(path);
        else if (IS("take port")) answer = take_port();
        else if (IS("service")) answer = service(path);
        else if (IS("may")) answer = may(atoi(path), strsep(&other, "\t"), other);
        else if (IS("play")) answer = play();
        else if (IS("ask")) answer = ask(path);
        else if (IS("load")) answer = load(path);
        else if (IS("start over")) answer = start_over(path);
        else if (IS("system call")) answer = system_call(path);
        else if (IS("end process")) answer = done(kill(atoi(path), SIGKILL));
        else if (IS("noise")) answer = noise();
        else if (IS("close errors")) answer = done(close(2));
        else if (IS("stay")) answer = stubborn(), stays = 1;
        fprintf(to, "%s\n", answer);
    }
    return stays;
}

static void do_tasks(const char *program) {
    char path[4096], unfinished[4096];
    snprintf(path, sizeof path, "%s.tasks", program);
    FILE *tasks = fopen(path, "r");
    if (!tasks) return;
    snprintf(path, sizeof path, "%s/answers", getenv("BANANA_ADDON_DATA"));
    snprintf(unfinished, sizeof unfinished, "%s.part", path);
    FILE *answers = fopen(unfinished, "w");
    if (!answers) exit(1);
    do_all(tasks, answers);
    fclose(answers);
    rename(unfinished, path);
}

int main(int count, char **arguments) {
    setvbuf(stdout, NULL, _IOLBF, 0);
    if (count > 1) puts(arguments[1]);
    if (getenv("BANANA_ADDON_DATA")) do_tasks(arguments[0]);
    int stays = do_all(stdin, stdout);
    // An add-on ends when its input does. This one was told not to.
    while (stays) pause();
    return 0;
}
