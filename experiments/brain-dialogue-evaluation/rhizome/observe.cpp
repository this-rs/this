// Offline ablation only. No chat template, sampling, output logits read, or shared KV.
#include "llama.h"
#include <algorithm>
#include <array>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

constexpr int dim = 896;
constexpr int capacity = 256;
constexpr std::array names = {"l_out-0", "l_out-5", "l_out-11", "l_out-19"};

struct Observation {
    int count = 0;
    int seen = 0;
    bool valid = true;
    std::array<std::array<float, dim>, names.size()> means = {};

    static bool collect(ggml_tensor * t, bool ask, void * data) {
        auto & o = *static_cast<Observation *>(data);
        auto layer = std::find_if(names.begin(), names.end(),
                                  [&](const char * name) { return !std::strcmp(t->name, name); });
        if (ask || layer == names.end()) return layer != names.end();
        int i = int(layer - names.begin());
        if (t->type != GGML_TYPE_F32 || !ggml_is_contiguous(t) || t->ne[0] != dim ||
            t->ne[1] != o.count || ggml_nelements(t) != o.count * dim || (o.seen & (1 << i))) {
            o.valid = false;
            return false;
        }
        o.seen |= 1 << i;
        std::vector<float> rows(o.count * dim);
        ggml_backend_tensor_get(t, rows.data(), 0, rows.size() * sizeof(float));
        for (int j = 0; j < o.count; ++j) {
            auto * v = rows.data() + j * dim;
            double sum = 0;
            for (int k = 0; k < dim; ++k) sum += double(v[k]) * v[k];
            if (!std::isfinite(sum) || sum <= 0) {
                o.valid = false;
                return false;
            }
            double scale = 1.0 / (std::sqrt(sum) * o.count);
            for (int k = 0; k < dim; ++k) o.means[i][k] += float(v[k] * scale);
        }
        return true;
    }
};

int main(int argc, char ** argv) {
    if (argc != 2) return 1;
    llama_backend_init();
    auto mp = llama_model_default_params();
    mp.n_gpu_layers = 0;
    auto * model = llama_model_load_from_file(argv[1], mp);
    if (!model || llama_model_n_embd(model) != dim || llama_model_n_layer(model) != 24) return 2;
    auto cp = llama_context_default_params();
    cp.n_ctx = cp.n_batch = cp.n_ubatch = capacity;
    cp.n_threads = cp.n_threads_batch = 3;
    Observation obs;
    cp.cb_eval = Observation::collect;
    cp.cb_eval_user_data = &obs;
    auto * ctx = llama_init_from_model(model, cp);
    if (!ctx) return 3;
    std::string text;
    auto * batch = llama_batch_ext_init(ctx);
    while (std::getline(std::cin, text)) {
        auto start = std::chrono::steady_clock::now();
        if (text.empty() || text.size() > 4096) return 4;
        obs = {};
        llama_token tokens[capacity];
        obs.count = llama_tokenize(llama_model_get_vocab(model), text.data(), int(text.size()),
                                   tokens, capacity, false, false);
        if (obs.count < 1 || obs.count > capacity) return 5;
        llama_memory_clear(llama_get_memory(ctx), true);
        llama_batch_ext_clear(batch);
        for (llama_pos pos = 0; pos < obs.count; ++pos) {
            int idx = llama_batch_ext_add_token(batch, 0, tokens[pos]);
            if (idx != pos || !llama_batch_ext_set_pos(batch, idx, &pos) ||
                !llama_batch_ext_set_output_logits(batch, idx, pos == obs.count - 1)) return 6;
        }
        if (llama_process(ctx, LLAMA_PROCESS_TYPE_DECODE, batch) != 0) return 7;
        llama_synchronize(ctx);
        if (!obs.valid || obs.seen != 15) {
            std::cerr << "missing layer, mask " << obs.seen << '\n';
            return 8;
        }
        auto duration = std::chrono::steady_clock::now() - start;
        int64_t micros = std::chrono::duration_cast<std::chrono::microseconds>(duration).count();
        std::cerr << "observed " << obs.count << " " << micros << '\n';
        for (const auto & layer : obs.means) {
            std::cout.write(reinterpret_cast<const char *>(layer.data()), sizeof(float) * dim);
        }
        if (!std::cout) return 9;
    }
    llama_batch_ext_free(batch);
    llama_free(ctx);
    llama_model_free(model);
    llama_backend_free();
    return std::cin.eof() ? 0 : 10;
}
