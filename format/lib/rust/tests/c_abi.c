/* The C interface, used as a C host uses it: load a file, evaluate it in a runtime with a module and guest memory,
 * run passes, convert an Atmosphere cheat file and write a file. Exit 0 when every check holds. */
#include <stdio.h>
#include <string.h>

#include "mncf.h"

static int failures;

static void check(int ok, const char *what)
{
    if (!ok) {
        printf("c_abi: %s\n", what);
        failures++;
    }
}

static uint8_t heap[0x200];
static uint8_t image[0x1000];

/* Guest memory: the module's image at its base, and the heap. */
static int read_guest(void *ctx, uint64_t address, void *out, size_t size)
{
    (void)ctx;
    if (address >= 0x8000000 && address + size <= 0x8000000 + sizeof image) {
        memcpy(out, image + (address - 0x8000000), size);
        return 1;
    }
    if (address >= 0x10000000 && address + size <= 0x10000000 + sizeof heap) {
        memcpy(out, heap + (address - 0x10000000), size);
        return 1;
    }
    return 0;
}

static const char FILE_TEXT[] =
    "format = \"mncf/1\"\n"
    "name = \"Example\"\n"
    "\n"
    "[game]\n"
    "platform = \"switch\"\n"
    "id = \"0100000000ABC000\"\n"
    "\n"
    "[builds.\"1.0.0\"]\n"
    "modules = { main = \"A1B2C3D4E5F60718\" }\n"
    "\n"
    "[[cheat]]\n"
    "id = \"money\"\n"
    "name = \"Money\"\n"
    "default = true\n"
    "\n"
    "  [[cheat.write]]\n"
    "  at = { region = \"heap\", offset = 0x10 }\n"
    "  type = \"u32\"\n"
    "  value = 9999\n"
    "\n"
    "[[cheat]]\n"
    "id = \"jump\"\n"
    "name = \"Jump\"\n"
    "\n"
    "  [[cheat.patch]]\n"
    "  at = { module = \"main\", offset = 0x100 }\n"
    "  expect = \"68 12 00 B9\"\n"
    "  bytes = \"69 12 00 B9\"\n";

int main(void)
{
    mncf_error err;
    mncf_module module;
    mncf_region region = {"heap", 0x10000000, sizeof heap};
    mncf_runtime rt;
    mncf_file *f;
    mncf_evaluation *ev;
    mncf_engine *eng;
    mncf_pass pass;
    int on = 0;
    char *text, *name = NULL;
    mncf_atmosphere_source src;
    mncf_convert_options opts;

    check(strcmp(mncf_version(), "1.1.0") == 0, "the version");
    f = mncf_load("format = 1\n", 11, NULL, NULL, &err);
    check(f == NULL && err.status == MNCF_ERR_FORMAT && strcmp(err.code, "format") == 0, "a file error");

    f = mncf_load(FILE_TEXT, sizeof FILE_TEXT - 1, NULL, NULL, &err);
    check(f != NULL, "the file loads");
    if (f == NULL) {
        return 1;
    }
    check(mncf_file_cheat_count(f) == 2 && strcmp(mncf_file_cheat_name(f, 1), "Jump") == 0, "the cheats");

    memset(image, 0, sizeof image);
    memcpy(image + 0x100, "\x68\x12\x00\xB9", 4);
    memset(&module, 0, sizeof module);
    module.name = "main";
    module.id = "A1B2C3D4E5F60718";
    module.base = 0x8000000;
    module.data = image;
    module.data_size = sizeof image;
    module.size = sizeof image;
    module.has_size = 1;
    mncf_runtime_init(&rt, "switch");
    rt.modules = &module;
    rt.module_count = 1;
    rt.regions = &region;
    rt.region_count = 1;
    rt.read = read_guest;

    ev = mncf_evaluate(f, &rt, NULL, &err);
    check(ev != NULL && mncf_evaluation_count(ev) == 2, "the evaluation");
    check(strcmp(mncf_evaluation_build(ev), "1.0.0") == 0, "the build");
    {
        const mncf_cheat_result *money = mncf_evaluation_cheat(ev, 0);
        const mncf_cheat_result *jump = mncf_evaluation_cheat(ev, 1);
        check(money->state == MNCF_STATE_ON && money->op_count == 1, "money is on");
        check(money->op_count == 1 && money->ops[0].address == 0x10000010 && money->ops[0].size == 4, "the write's place");
        check(jump->state == MNCF_STATE_OFF && jump->op_count == 1 && jump->ops[0].bytes[0] == 0x69, "the patch");
    }
    mncf_evaluation_free(ev);

    eng = mncf_engine_new(f, &rt, NULL, 60, &err);
    check(eng != NULL, "the engine");
    check(mncf_engine_switch(eng, "jump", 1, &on) == MNCF_OK && on, "switching jump on");
    check(mncf_engine_tick(eng, NULL, NULL, NULL, &pass) == MNCF_OK && pass.number == 1, "a pass");
    check(pass.change_count == 2, "two changes");
    if (pass.change_count == 2) {
        check(pass.changes[0].kind == MNCF_CHANGE_PATCH && pass.changes[0].address == 0x8000100, "the patch first");
        check(pass.changes[1].kind == MNCF_CHANGE_WRITE && strcmp(pass.changes[1].cheat, "money") == 0, "then the write");
    }
    check(mncf_engine_stop(eng, &pass) == MNCF_OK && pass.change_count == 1, "the stop");
    if (pass.change_count == 1) {
        check(pass.changes[0].kind == MNCF_CHANGE_RESTORE && pass.changes[0].bytes[0] == 0x68, "the restore");
    }
    mncf_engine_free(eng);

    text = mncf_write(f);
    check(text != NULL && strncmp(text, "format = \"mncf/1\"\n", 18) == 0, "the writer");
    mncf_string_free(text);

    text = mncf_to_atmosphere(f, "1.0.0", NULL, 0, "core", &name, &err);
    check(text != NULL && strcmp(name, "A1B2C3D4E5F60718.txt") == 0, "back to Atmosphere");
    check(text != NULL && strstr(text, "[Money]\n") != NULL, "the Atmosphere text");
    mncf_string_free(text);
    mncf_string_free(name);

    memset(&src, 0, sizeof src);
    src.build_id = "0123456789ABCDEF";
    src.text = "[Health]\n04100000 00000010 0000270F\n";
    src.version = "1.0.0";
    memset(&opts, 0, sizeof opts);
    opts.game_id = "0100000000ABC000";
    opts.values = 1;
    text = mncf_convert_atmosphere(&src, 1, &opts, &err);
    check(text != NULL && strstr(text, "[[cheat.write]]") != NULL, "the converter");
    mncf_string_free(text);
    src.text = "not a cheat file";
    text = mncf_convert_atmosphere(&src, 1, &opts, &err);
    check(text == NULL && strcmp(err.code, "atmosphere") == 0, "a converter error");

    mncf_free(f);
    if (failures == 0) {
        printf("c_abi: every check holds\n");
    }
    return failures != 0;
}
