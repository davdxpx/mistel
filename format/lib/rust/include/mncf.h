/*
 * mncf.h: the C interface of the Rust library for the Mistel Native Cheat Format, version 1 (mncf/1).
 *
 * Generated from src/ffi.rs by cbindgen; do not edit. The reading part has the names, structures and meaning of
 * the C library's mncf.h (format/lib/c/include/mncf.h), so a host can link either library for loading, trust,
 * evaluating and the pass engine. Writing, converting and the names of a file's cheats are only here.
 * MIT License, as all of format/.
 */

#ifndef MNCF_RUST_H
#define MNCF_RUST_H

#include <stddef.h>
#include <stdint.h>

#define MNCF_CAP_GUEST_READ 1

#define MNCF_CAP_GUEST_WRITE 2

#define MNCF_CAP_CODE_BYTES 4

#define MNCF_CAP_CODE_HOOK 8

#define MNCF_CAP_BUTTONS 16

#define MNCF_CAP_DISPLAY 32

#define MNCF_CAP_ALL 63

/*
 The cheats of a file in one runtime, pass by pass.
 */
typedef struct mncf_engine mncf_engine;

/*
 The build that runs and every cheat's state, reason and resolved operations.
 */
typedef struct mncf_evaluation mncf_evaluation;

/*
 A loaded file.
 */
typedef struct mncf_file mncf_file;

/*
 The keys a reader trusts.
 */
typedef struct mncf_trust mncf_trust;

typedef int mncf_number_kind;

/*
 A number of the format: a whole number from -(2^64 - 1) to 2^64 - 1, a float, or a boolean.
 */
typedef struct mncf_number {
  mncf_number_kind kind;
  /*
   INT: the value is -magnitude.
   */
  int negative;
  /*
   INT: the absolute value; BOOL: 0 or 1.
   */
  uint64_t magnitude;
  /*
   FLOAT.
   */
  double real;
  /*
   INT: the bits above the lowest 64 of the magnitude.
   */
  int huge;
} mncf_number;

/*
 One function for all memory, as in the C library. This library does not call it.
 */
typedef struct mncf_allocator {
  void *(*fn)(void*, void*, size_t, size_t);
  void *ctx;
} mncf_allocator;

/*
 What went wrong: `MNCF_OK` or one of the `MNCF_ERR_*` values.
 */
typedef int mncf_status;

/*
 An error as a code and a message. `code` is the full code ("schema:game.id"); a code longer than the buffer is
 cut at a character boundary.
 */
typedef struct mncf_error {
  mncf_status status;
  char code[256];
  char message[256];
} mncf_error;

/*
 A code module that runs: its name and identity, where it is loaded, and its bytes as the module file gave
 them.
 */
typedef struct mncf_module {
  const char *name;
  const char *id;
  uint64_t base;
  const uint8_t *data;
  size_t data_size;
  uint64_t size;
  int has_size;
  int has_code;
  int has_rodata;
  int has_data;
  uint64_t code_start;
  uint64_t code_end;
  uint64_t rodata_start;
  uint64_t rodata_end;
  uint64_t data_start;
  uint64_t data_end;
} mncf_module;

typedef struct mncf_region {
  const char *name;
  uint64_t base;
  uint64_t size;
} mncf_region;

/*
 Reads size bytes of guest memory at address into out. Returns 1, or 0 where there is no guest memory.
 */
typedef int (*mncf_read_fn)(void*, uint64_t, void*, size_t);

typedef struct mncf_rewritten {
  const char *module;
  uint64_t offset;
  uint64_t length;
} mncf_rewritten;

/*
 What the runtime that applies a file has and knows (section 11). mncf_runtime_init fills in the defaults.
 */
typedef struct mncf_runtime {
  const char *platform;
  const char *game_id;
  const char *arch;
  const struct mncf_module *modules;
  size_t module_count;
  const struct mncf_region *regions;
  size_t region_count;
  mncf_read_fn read;
  void *read_ctx;
  unsigned int capabilities;
  const char *const *extensions;
  size_t extension_count;
  const char *const *raw_syntaxes;
  size_t raw_syntax_count;
  const char *build;
  const char *const *held;
  size_t held_count;
  const char *const *unsupported;
  size_t unsupported_count;
  const struct mncf_rewritten *rewritten;
  size_t rewritten_count;
} mncf_runtime;

typedef int mncf_state;

typedef int mncf_type;

typedef int mncf_op_kind;

typedef int mncf_compare;

typedef int mncf_change_kind;

/*
 A value the player chose: "cheat.value" and the number.
 */
typedef struct mncf_choice_value {
  const char *key;
  struct mncf_number value;
} mncf_choice_value;

/*
 What the player chose: cheats switched on or off against their default, and values.
 */
typedef struct mncf_choices {
  const char *const *on;
  size_t on_count;
  const char *const *off;
  size_t off_count;
  const struct mncf_choice_value *values;
  size_t value_count;
} mncf_choices;

typedef int mncf_uses;

typedef int mncf_action;

typedef int mncf_when_value;

/*
 An operation of a cheat, resolved for the runtime (section 11.2).
 */
typedef struct mncf_op {
  mncf_op_kind kind;
  int resolved;
  uint64_t address;
  const char *module;
  uint64_t offset;
  mncf_type type;
  const uint8_t *expect;
  size_t expect_size;
  const uint8_t *bytes;
  size_t size;
  mncf_action action;
  int has_value;
  struct mncf_number value;
  mncf_compare compare;
  mncf_when_value value_kind;
  struct mncf_number low;
  struct mncf_number high;
  uint64_t other_address;
  mncf_type other_type;
  const char *label;
  const char *syntax;
  const char *build;
  const char *code;
} mncf_op;

typedef struct mncf_cheat_result {
  const char *id;
  mncf_state state;
  const char *reason;
  mncf_uses uses;
  const struct mncf_op *ops;
  size_t op_count;
} mncf_cheat_result;

typedef struct mncf_change {
  mncf_change_kind kind;
  uint64_t address;
  const uint8_t *bytes;
  size_t size;
  const char *cheat;
  mncf_action action;
  int has_value;
  struct mncf_number value;
  const char *syntax;
  const char *build;
  const char *code;
} mncf_change;

/*
 A value a monitor read in a pass.
 */
typedef struct mncf_shown {
  const char *cheat;
  const char *label;
  mncf_type type;
  struct mncf_number value;
} mncf_shown;

/*
 What one pass did. Code changes come first, in address order, then writes and raw entries in file order.
 */
typedef struct mncf_pass {
  uint64_t number;
  const struct mncf_change *changes;
  size_t change_count;
  const struct mncf_shown *shown;
  size_t shown_count;
} mncf_pass;

/*
 One Atmosphère cheat file for one build. `module` is the bytes of the build's main module (an NSO file, or a
 plain image of code), or NULL; with it, patches get `expect` and patterns.
 */
typedef struct mncf_atmosphere_source {
  const char *build_id;
  const char *text;
  const char *version;
  const uint8_t *module;
  size_t module_size;
  const char *build_key;
} mncf_atmosphere_source;

/*
 What a conversion gives the converted file. NULL strings are not given; `values` turns movz and fmov patches
 into values the player sets.
 */
typedef struct mncf_convert_options {
  const char *game_id;
  /*
   "switch" where NULL.
   */
  const char *platform;
  const char *game_name;
  const char *name;
  const char *origin;
  const char *const *authors;
  size_t author_count;
  int values;
} mncf_convert_options;

/*
 One IPS, IPS32 or IPSwitch patch file and the bytes of the module it patches (an NSO file, or a plain image).
 */
typedef struct mncf_patch_source {
  const uint8_t *data;
  size_t size;
  const uint8_t *module;
  size_t module_size;
  const char *file_name;
  const char *set_name;
  /*
   "main" where NULL.
   */
  const char *module_name;
  const char *build_id;
  const char *version;
  const char *build_key;
} mncf_patch_source;

#define MNCF_OK 0

#define MNCF_ERR_SIZE 1

#define MNCF_ERR_ENCODING 2

#define MNCF_ERR_TOML 3

#define MNCF_ERR_FORMAT 4

#define MNCF_ERR_PLATFORM 5

#define MNCF_ERR_SCHEMA 6

#define MNCF_ERR_DUPLICATE_ID 7

#define MNCF_ERR_ZIP 8

#define MNCF_ERR_MANIFEST 9

#define MNCF_ERR_PATH 10

#define MNCF_ERR_MEMORY 11

#define MNCF_ERR_ARGUMENT 12

#define MNCF_ERR_STATE 13

/*
 A converter's error: `atmosphere`, `patch` or `source` (spec, Appendix D). Not in the C library.
 */
#define MNCF_ERR_CONVERT 14

#define MNCF_NUMBER_NONE 0

#define MNCF_NUMBER_INT 1

#define MNCF_NUMBER_FLOAT 2

#define MNCF_NUMBER_BOOL 3

#define MNCF_STATE_OFF 0

#define MNCF_STATE_ON 1

#define MNCF_STATE_WAITING 2

#define MNCF_STATE_REFUSED 3

#define MNCF_TYPE_NONE 0

#define MNCF_TYPE_U8 1

#define MNCF_TYPE_U16 2

#define MNCF_TYPE_U32 3

#define MNCF_TYPE_U64 4

#define MNCF_TYPE_S8 5

#define MNCF_TYPE_S16 6

#define MNCF_TYPE_S32 7

#define MNCF_TYPE_S64 8

#define MNCF_TYPE_F32 9

#define MNCF_TYPE_F64 10

#define MNCF_TYPE_BOOL 11

#define MNCF_TYPE_BYTES 12

#define MNCF_OP_PATCH 1

#define MNCF_OP_WRITE 2

#define MNCF_OP_OVERRIDE 3

#define MNCF_OP_READ 4

#define MNCF_OP_WHEN 5

#define MNCF_OP_RAW 6

#define MNCF_ACTION_NONE 0

#define MNCF_ACTION_RETURN 1

#define MNCF_ACTION_SKIP 2

#define MNCF_COMPARE_NONE 0

#define MNCF_COMPARE_EQ 1

#define MNCF_COMPARE_NE 2

#define MNCF_COMPARE_LT 3

#define MNCF_COMPARE_LE 4

#define MNCF_COMPARE_GT 5

#define MNCF_COMPARE_GE 6

#define MNCF_COMPARE_AND 7

#define MNCF_COMPARE_NAND 8

#define MNCF_COMPARE_BETWEEN 9

#define MNCF_COMPARE_CHANGED 10

#define MNCF_WHEN_NONE 0

#define MNCF_WHEN_NUMBER 1

#define MNCF_WHEN_RANGE 2

#define MNCF_WHEN_PLACE 3

#define MNCF_USES_NONE 0

#define MNCF_USES_CORE 1

#define MNCF_USES_RAW 2

#define MNCF_CHANGE_PATCH 1

#define MNCF_CHANGE_RESTORE 2

#define MNCF_CHANGE_HOOK 3

#define MNCF_CHANGE_UNHOOK 4

#define MNCF_CHANGE_WRITE 5

#define MNCF_CHANGE_RAW 6

#ifdef __cplusplus
extern "C" {
#endif // __cplusplus

/*
 The version of the library that runs.
 */
const char *mncf_version(void);

/*
 Frees a string this library made for the caller. NULL does nothing.
 */
void mncf_string_free(char *s);

struct mncf_number mncf_number_int(int64_t v);

struct mncf_number mncf_number_uint(uint64_t v);

struct mncf_number mncf_number_float(double v);

struct mncf_number mncf_number_bool(int v);

/*
 The number as a signed 64-bit value; 0 where it is no whole number that fits.
 */
int mncf_number_to_int64(struct mncf_number n, int64_t *out);

struct mncf_trust *mncf_trust_new(const struct mncf_allocator *alloc);

mncf_status mncf_trust_add(struct mncf_trust *trust, const char *name, const uint8_t *public_key);

mncf_status mncf_trust_revoke(struct mncf_trust *trust, const char *key_id);

/*
 A trust list from the text of a trust list file (`format = "mncf-keys/1"`). NULL with err on failure.
 */
struct mncf_trust *mncf_trust_read(const char *data,
                                   size_t size,
                                   const struct mncf_allocator *alloc,
                                   struct mncf_error *err);

void mncf_trust_free(struct mncf_trust *trust);

/*
 The key id of a public key: 16 lower-case hexadecimal digits and a NUL byte.
 */
void mncf_key_id(const uint8_t *public_key, char *out);

/*
 Whether the signature is a valid Ed25519 signature of the message (section 12).
 */
int mncf_ed25519_verify(const uint8_t *public_key,
                        const void *message,
                        size_t size,
                        const uint8_t *sig);

void mncf_sha256(const void *data, size_t size, uint8_t *out);

/*
 The signature line, with its line end, that signs these bytes with a 32-byte secret key (section 12), for
 signing offline on the author's own machine. The caller frees it with mncf_string_free. Not in the C library.
 */
char *mncf_sign_line(const void *data,
                     size_t size,
                     const uint8_t *secret_key);

/*
 Reads and checks an `.mncf` file. NULL with err when the file cannot be used at all (Appendix D).
 */
struct mncf_file *mncf_load(const void *data,
                            size_t size,
                            const struct mncf_trust *trust,
                            const struct mncf_allocator *alloc,
                            struct mncf_error *err);

void mncf_free(struct mncf_file *file);

/*
 How many cheats the file has. Not in the C library, which gives them in mncf_file_info.
 */
size_t mncf_file_cheat_count(const struct mncf_file *file);

/*
 The id of the cheat at that index, or NULL. Not in the C library.
 */
const char *mncf_file_cheat_id(const struct mncf_file *file, size_t index);

/*
 The name of the cheat at that index ("" for a cheat refused for a missing name), or NULL. Not in the C library.
 */
const char *mncf_file_cheat_name(const struct mncf_file *file,
                                 size_t index);

/*
 The file as text in the writer's layout, without its signature lines. The caller frees it with
 mncf_string_free. Not in the C library.
 */
char *mncf_write(const struct mncf_file *file);

/*
 Fills in a runtime of a platform with every capability, the extensions raw/1 and arm64-imm/1, the raw syntax
 atmosphere, and nothing else.
 */
void mncf_runtime_init(struct mncf_runtime *rt,
                       const char *platform);

const char *mncf_state_name(mncf_state state);

const char *mncf_type_name(mncf_type t);

const char *mncf_op_name(mncf_op_kind kind);

const char *mncf_compare_name(mncf_compare op);

const char *mncf_change_name(mncf_change_kind kind);

/*
 The build that runs and every cheat's state, reason and resolved operations. choices may be NULL.
 */
struct mncf_evaluation *mncf_evaluate(const struct mncf_file *file,
                                      const struct mncf_runtime *rt,
                                      const struct mncf_choices *choices_,
                                      struct mncf_error *err);

void mncf_evaluation_free(struct mncf_evaluation *ev);

/*
 The key of the build that runs, or NULL.
 */
const char *mncf_evaluation_build(const struct mncf_evaluation *ev);

size_t mncf_evaluation_count(const struct mncf_evaluation *ev);

const struct mncf_cheat_result *mncf_evaluation_cheat(const struct mncf_evaluation *ev, size_t i);

/*
 The cheats of a file in one runtime, pass by pass. rate is the number of passes per second, above 0. The
 runtime and what it points at are copied; its reader is called until the engine is freed.
 */
struct mncf_engine *mncf_engine_new(const struct mncf_file *file,
                                    const struct mncf_runtime *rt,
                                    const struct mncf_choices *choices_,
                                    double rate,
                                    struct mncf_error *err);

void mncf_engine_free(struct mncf_engine *eng);

/*
 Switches a cheat on or off as the player does. A master cheat and a refused cheat are not switched.
 */
mncf_status mncf_engine_switch(struct mncf_engine *eng, const char *cheat_id, int on, int *is_on);

/*
 Sets a value: "cheat.value". A value that does not fit refuses the cheat with value-out-of-range.
 */
mncf_status mncf_engine_set_value(struct mncf_engine *eng,
                                  const char *key,
                                  struct mncf_number value);

/*
 The buttons held from now on.
 */
mncf_status mncf_engine_hold(struct mncf_engine *eng, const char *const *buttons, size_t count);

/*
 A press shorter than a pass, "ZL+R".
 */
mncf_status mncf_engine_press(struct mncf_engine *eng, const char *combination);

/*
 Runs one pass. read reads guest memory as it is at this pass (NULL: the runtime's reader); now is the time in
 seconds, or NULL to count passes. The changes stay valid until the next call on the engine.
 */
mncf_status mncf_engine_tick(struct mncf_engine *eng,
                             mncf_read_fn read,
                             void *read_ctx,
                             const double *now,
                             struct mncf_pass *out);

/*
 Switches every cheat off; out gets the changes that put back every place the cheats changed.
 */
mncf_status mncf_engine_stop(struct mncf_engine *eng, struct mncf_pass *out);

/*
 The build that runs, or NULL.
 */
const char *mncf_engine_build(const struct mncf_engine *eng);

/*
 A cheat's state now, by its index in the file; *reason gets its reason ("" for none).
 */
mncf_state mncf_engine_state(const struct mncf_engine *eng, size_t index, const char **reason);

/*
 The `.mncf` text of one or more Atmosphère cheat files of the same game. NULL with err (`atmosphere` or
 `source`) when they cannot become a file. The caller frees the text with mncf_string_free.
 */
char *mncf_convert_atmosphere(const struct mncf_atmosphere_source *sources,
                              size_t count,
                              const struct mncf_convert_options *opts,
                              struct mncf_error *err);

/*
 The `.mncf` text of one or more patch files of the same game. NULL with err (`patch` or `source`) when they
 cannot become a file. The caller frees the text with mncf_string_free.
 */
char *mncf_convert_patches(const struct mncf_patch_source *sources,
                           size_t count,
                           const struct mncf_convert_options *opts,
                           struct mncf_error *err);

/*
 One build of a loaded file as an Atmosphère cheat file, within Atmosphère's limits: the text, and in *name the
 file name (`<build ID>.txt`). `module` is the main module of that build, or NULL; `prefer` is "raw" or "core"
 (NULL: "raw"). The caller frees both with mncf_string_free. NULL with err for a build the file does not have
 and no module names.
 */
char *mncf_to_atmosphere(const struct mncf_file *file,
                         const char *build,
                         const uint8_t *module,
                         size_t module_size,
                         const char *prefer,
                         char **name,
                         struct mncf_error *err);

#ifdef __cplusplus
}  // extern "C"
#endif  // __cplusplus

#endif  /* MNCF_RUST_H */
