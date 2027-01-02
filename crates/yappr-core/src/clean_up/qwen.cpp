// Runs a Qwen3 language model on the processor, with the ggml that the speech
// engine brings along. A second one next to it would clash with it.
//
// It's compiled against that ggml's own headers, so a new version of the
// engine that no longer fits stops the build instead of crashing later.

#include "ggml-alloc.h"
#include "ggml-backend.h"
#include "ggml.h"
#include "gguf.h"

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

namespace {

constexpr size_t MOST_NODES = 4096;

struct Layer {
    ggml_tensor *attn_norm, *q, *k, *v, *o, *q_norm, *k_norm;
    ggml_tensor *ffn_norm, *gate, *down, *up;
    // What was read so far, one row for each token.
    ggml_tensor *keys, *values;
};

struct Fault {
    std::string why;
};

} // namespace

struct yappr_qwen {
    gguf_context *file = nullptr;
    ggml_context *weights = nullptr;
    void *map = MAP_FAILED;
    size_t size = 0;
    ggml_backend_t backend = nullptr;
    ggml_backend_buffer_t mapped = nullptr;
    ggml_context *memory = nullptr;
    ggml_backend_buffer_t memory_buffer = nullptr;
    ggml_gallocr_t work = nullptr;

    std::vector<Layer> layers;
    ggml_tensor *embedding = nullptr, *norm = nullptr, *output = nullptr;
    int64_t heads = 0, shared_heads = 0, head_size = 0, context = 0;
    int trained_context = 0;
    float epsilon = 0, rope_base = 0;

    ~yappr_qwen() {
        ggml_gallocr_free(work);
        ggml_backend_buffer_free(memory_buffer);
        ggml_free(memory);
        ggml_backend_buffer_free(mapped);
        ggml_free(weights);
        gguf_free(file);
        if (backend) ggml_backend_free(backend);
        if (map != MAP_FAILED) munmap(map, size);
    }

    int64_t key(const char *name, gguf_type type) const {
        const int64_t id = gguf_find_key(file, name);
        if (id < 0 || gguf_get_kv_type(file, id) != type) throw Fault{std::string("it has no ") + name};
        return id;
    }

    uint32_t number(const char *name) const { return gguf_get_val_u32(file, key(name, GGUF_TYPE_UINT32)); }
    float fraction(const char *name) const { return gguf_get_val_f32(file, key(name, GGUF_TYPE_FLOAT32)); }

    ggml_tensor *tensor(const std::string &name, int64_t columns, int64_t rows) const {
        ggml_tensor *t = ggml_get_tensor(weights, name.c_str());
        if (!t || t->ne[0] != columns || t->ne[1] != rows || t->ne[2] != 1 || t->ne[3] != 1)
            throw Fault{"it has no fitting " + name};
        return t;
    }

    void open(const char *path, int threads, int tokens);
    ggml_tensor *build(ggml_context *ctx, ggml_cgraph *graph, ggml_tensor *input, ggml_tensor *positions,
                       ggml_tensor *mask, ggml_tensor *wanted, int64_t past);
    void read(const int32_t *tokens, int count, int past, int wanted, int32_t *next);
};

void yappr_qwen::open(const char *path, int threads, int tokens) {
    file = gguf_init_from_file(path, {/* no_alloc */ true, &weights});
    if (!file || !weights) throw Fault{"it isn't a GGUF file"};
    const std::string kind = gguf_get_val_str(file, key("general.architecture", GGUF_TYPE_STRING));
    if (kind != "qwen3") throw Fault{"it's a " + kind + " model"};

    const int fd = ::open(path, O_RDONLY | O_CLOEXEC);
    struct stat about {};
    if (fd < 0 || fstat(fd, &about) != 0) {
        if (fd >= 0) close(fd);
        throw Fault{"it can't be read"};
    }
    size = size_t(about.st_size);
    // Pages that aren't needed can be dropped again, which ordinary memory can't.
    map = mmap(nullptr, size, PROT_READ, MAP_PRIVATE, fd, 0);
    close(fd);
    if (map == MAP_FAILED) throw Fault{"it can't be mapped"};

    backend = ggml_backend_init_by_type(GGML_BACKEND_DEVICE_TYPE_CPU, nullptr);
    if (!backend) throw Fault{"there is no module for this processor"};
    auto registry = ggml_backend_dev_backend_reg(ggml_backend_get_device(backend));
    auto set_threads = reinterpret_cast<ggml_backend_set_n_threads_t>(
        ggml_backend_reg_get_proc_address(registry, "ggml_backend_set_n_threads"));
    if (set_threads) set_threads(backend, threads);

    const size_t start = gguf_get_data_offset(file);
    if (start > size) throw Fault{"it's cut off"};
    char *data = static_cast<char *>(map) + start;
    mapped = ggml_backend_cpu_buffer_from_ptr(data, size - start);
    if (!mapped) throw Fault{"it can't be mapped"};
    for (int64_t i = 0; i < gguf_get_n_tensors(file); i++) {
        ggml_tensor *t = ggml_get_tensor(weights, gguf_get_tensor_name(file, i));
        const size_t offset = gguf_get_tensor_offset(file, i);
        const size_t room = size - start;
        if (!t || offset > room || ggml_nbytes(t) > room - offset) throw Fault{"it's cut off"};
        if (ggml_backend_tensor_alloc(mapped, t, data + offset) != GGML_STATUS_SUCCESS)
            throw Fault{"it can't be mapped"};
    }

    const int64_t count = number("qwen3.block_count");
    const int64_t width = number("qwen3.embedding_length");
    const int64_t inner = number("qwen3.feed_forward_length");
    heads = number("qwen3.attention.head_count");
    shared_heads = number("qwen3.attention.head_count_kv");
    head_size = number("qwen3.attention.key_length");
    trained_context = int(number("qwen3.context_length"));
    epsilon = fraction("qwen3.attention.layer_norm_rms_epsilon");
    rope_base = fraction("qwen3.rope.freq_base");
    context = tokens;
    const int64_t words = int64_t(gguf_get_arr_n(file, key("tokenizer.ggml.tokens", GGUF_TYPE_ARRAY)));
    if (count < 1 || count > 100 || !heads || !shared_heads || heads % shared_heads || !head_size)
        throw Fault{"its size makes no sense"};

    embedding = tensor("token_embd.weight", width, words);
    norm = tensor("output_norm.weight", width, 1);
    output = ggml_get_tensor(weights, "output.weight") ? tensor("output.weight", width, words) : embedding;

    memory = ggml_init({ggml_tensor_overhead() * size_t(count * 2 + 1), nullptr, true});
    if (!memory) throw Fault{"out of memory"};
    const int64_t shared = head_size * shared_heads;
    for (int64_t i = 0; i < count; i++) {
        const std::string at = "blk." + std::to_string(i) + ".";
        layers.push_back({
            tensor(at + "attn_norm.weight", width, 1),
            tensor(at + "attn_q.weight", width, head_size * heads),
            tensor(at + "attn_k.weight", width, shared),
            tensor(at + "attn_v.weight", width, shared),
            tensor(at + "attn_output.weight", head_size * heads, width),
            tensor(at + "attn_q_norm.weight", head_size, 1),
            tensor(at + "attn_k_norm.weight", head_size, 1),
            tensor(at + "ffn_norm.weight", width, 1),
            tensor(at + "ffn_gate.weight", width, inner),
            tensor(at + "ffn_down.weight", inner, width),
            tensor(at + "ffn_up.weight", width, inner),
            ggml_new_tensor_2d(memory, GGML_TYPE_F16, shared, context),
            ggml_new_tensor_2d(memory, GGML_TYPE_F16, shared, context),
        });
    }
    memory_buffer = ggml_backend_alloc_ctx_tensors_from_buft(memory, ggml_backend_cpu_buffer_type());
    work = ggml_gallocr_new(ggml_backend_cpu_buffer_type());
    if (!memory_buffer || !work) throw Fault{"out of memory"};
}

ggml_tensor *yappr_qwen::build(ggml_context *ctx, ggml_cgraph *graph, ggml_tensor *input, ggml_tensor *positions,
                               ggml_tensor *mask, ggml_tensor *wanted, int64_t past) {
    const int64_t count = input->ne[0];
    const int64_t all = past + count;
    auto normed = [&](ggml_tensor *x, ggml_tensor *by) { return ggml_mul(ctx, ggml_rms_norm(ctx, x, epsilon), by); };
    auto turned = [&](ggml_tensor *x) {
        return ggml_rope_ext(ctx, x, positions, nullptr, int(head_size), GGML_ROPE_TYPE_NEOX, trained_context,
                             rope_base, 1.0f, 0.0f, 1.0f, 32.0f, 1.0f);
    };
    // Adds this round to the memory, and gives back all of it by head.
    auto remembered = [&](ggml_tensor *all_rows, ggml_tensor *x) {
        const size_t row = all_rows->nb[1];
        ggml_tensor *place = ggml_view_2d(ctx, all_rows, all_rows->ne[0], count, row, row * size_t(past));
        ggml_build_forward_expand(graph, ggml_cpy(ctx, ggml_reshape_2d(ctx, x, all_rows->ne[0], count), place));
        ggml_tensor *rows = ggml_view_3d(ctx, all_rows, head_size, shared_heads, all,
                                         ggml_row_size(all_rows->type, head_size), row, 0);
        return ggml_permute(ctx, rows, 0, 2, 1, 3);
    };

    ggml_tensor *x = ggml_get_rows(ctx, embedding, input);
    for (const Layer &layer : layers) {
        ggml_tensor *in = normed(x, layer.attn_norm);
        ggml_tensor *q = ggml_reshape_3d(ctx, ggml_mul_mat(ctx, layer.q, in), head_size, heads, count);
        ggml_tensor *k = ggml_reshape_3d(ctx, ggml_mul_mat(ctx, layer.k, in), head_size, shared_heads, count);
        ggml_tensor *v = ggml_mul_mat(ctx, layer.v, in);
        q = turned(normed(q, layer.q_norm));
        k = turned(normed(k, layer.k_norm));
        // In this order, so the attention doesn't look before it's there.
        ggml_build_forward_expand(graph, q);
        k = remembered(layer.keys, k);
        v = remembered(layer.values, v);
        ggml_tensor *seen = ggml_flash_attn_ext(ctx, ggml_permute(ctx, q, 0, 2, 1, 3), k, v, mask,
                                                1.0f / std::sqrt(float(head_size)), 0.0f, 0.0f);
        ggml_tensor *a = ggml_mul_mat(ctx, layer.o, ggml_reshape_2d(ctx, seen, head_size * heads, count));
        if (&layer == &layers.back()) {
            a = ggml_get_rows(ctx, a, wanted);
            x = ggml_get_rows(ctx, x, wanted);
        }
        x = ggml_add(ctx, a, x);
        in = normed(x, layer.ffn_norm);
        ggml_tensor *open = ggml_silu(ctx, ggml_mul_mat(ctx, layer.gate, in));
        ggml_tensor *f = ggml_mul(ctx, ggml_mul_mat(ctx, layer.up, in), open);
        x = ggml_add(ctx, ggml_mul_mat(ctx, layer.down, f), x);
    }
    ggml_tensor *best = ggml_argmax(ctx, ggml_mul_mat(ctx, output, normed(x, norm)));
    ggml_build_forward_expand(graph, best);
    return best;
}

void yappr_qwen::read(const int32_t *tokens, int count, int past, int wanted, int32_t *next) {
    if (count < 1 || past < 0 || wanted < 1 || wanted > count || int64_t(past) + count > context)
        throw Fault{"too many tokens"};
    for (int i = 0; i < count; i++)
        if (tokens[i] < 0 || tokens[i] >= embedding->ne[1]) throw Fault{"no such token"};

    ggml_context *ctx = ggml_init(
        {ggml_tensor_overhead() * MOST_NODES + ggml_graph_overhead_custom(MOST_NODES, false), nullptr, true});
    if (!ctx) throw Fault{"out of memory"};
    struct Free {
        ggml_context *ctx;
        ~Free() { ggml_free(ctx); }
    } free_it{ctx};
    ggml_cgraph *graph = ggml_new_graph_custom(ctx, MOST_NODES, false);
    const int64_t all = int64_t(past) + count;
    ggml_tensor *input = ggml_new_tensor_1d(ctx, GGML_TYPE_I32, count);
    ggml_tensor *positions = ggml_new_tensor_1d(ctx, GGML_TYPE_I32, count);
    ggml_tensor *mask = ggml_new_tensor_2d(ctx, GGML_TYPE_F16, all, count);
    ggml_tensor *rows = ggml_new_tensor_1d(ctx, GGML_TYPE_I32, wanted);
    for (ggml_tensor *t : {input, positions, mask, rows}) ggml_set_input(t);
    ggml_tensor *best = build(ctx, graph, input, positions, mask, rows, past);
    ggml_set_output(best);
    if (!ggml_gallocr_alloc_graph(work, graph)) throw Fault{"out of memory"};

    std::vector<int32_t> numbers(tokens, tokens + count);
    ggml_backend_tensor_set(input, numbers.data(), 0, ggml_nbytes(input));
    for (int i = 0; i < count; i++) numbers[size_t(i)] = past + i;
    ggml_backend_tensor_set(positions, numbers.data(), 0, ggml_nbytes(positions));
    for (int i = 0; i < wanted; i++) numbers[size_t(i)] = count - wanted + i;
    ggml_backend_tensor_set(rows, numbers.data(), 0, ggml_nbytes(rows));
    // Nothing sees what comes after it.
    std::vector<ggml_fp16_t> hidden(size_t(all * count), ggml_fp32_to_fp16(0.0f));
    const ggml_fp16_t never = ggml_fp32_to_fp16(-INFINITY);
    for (int64_t i = 0; i < count; i++)
        for (int64_t j = past + i + 1; j < all; j++) hidden[size_t(i * all + j)] = never;
    ggml_backend_tensor_set(mask, hidden.data(), 0, ggml_nbytes(mask));

    if (ggml_backend_graph_compute(backend, graph) != GGML_STATUS_SUCCESS) throw Fault{"it couldn't be computed"};
    ggml_backend_tensor_get(best, next, 0, ggml_nbytes(best));
}

extern "C" {

void yappr_qwen_close(yappr_qwen *model) { delete model; }

// On failure it's null, and `why` says why.
yappr_qwen *yappr_qwen_open(const char *path, int threads, int context, char *why, size_t room) {
    auto *model = new (std::nothrow) yappr_qwen;
    std::string fault = "out of memory";
    try {
        if (model) {
            model->open(path, threads, context);
            return model;
        }
    } catch (const Fault &f) {
        fault = f.why;
    } catch (...) {
    }
    delete model;
    snprintf(why, room, "%s", fault.c_str());
    return nullptr;
}

// The words it knows, or with `merges` the pairs of them that belong together.
size_t yappr_qwen_words(const yappr_qwen *model, bool merges) {
    const int64_t id = gguf_find_key(model->file, merges ? "tokenizer.ggml.merges" : "tokenizer.ggml.tokens");
    if (id < 0 || gguf_get_kv_type(model->file, id) != GGUF_TYPE_ARRAY ||
        gguf_get_arr_type(model->file, id) != GGUF_TYPE_STRING)
        return 0;
    return gguf_get_arr_n(model->file, id);
}

const char *yappr_qwen_word(const yappr_qwen *model, bool merges, size_t i) {
    const int64_t id = gguf_find_key(model->file, merges ? "tokenizer.ggml.merges" : "tokenizer.ggml.tokens");
    return gguf_get_arr_str(model->file, id, i);
}

// Reads `tokens` after the first `past` ones it already knows. `next` gets the
// likeliest token after each of the last `wanted`.
bool yappr_qwen_read(yappr_qwen *model, const int32_t *tokens, int count, int past, int wanted, int32_t *next) {
    try {
        model->read(tokens, count, past, wanted, next);
        return true;
    } catch (...) {
        return false;
    }
}
}
