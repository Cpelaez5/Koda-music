// Minimal C interface to Signalsmith Stretch (MIT, header-only) for Koda's pitch shifter.
// Written by hand instead of generated with bindgen, so no libclang is needed to build Koda.
// Every call after `koda_stretch_create` is allocation-free and safe on the audio thread.

#include <stddef.h>
#include "signalsmith-stretch/signalsmith-stretch.h"

namespace {

// Channel-major view of an interleaved buffer, the shape `SignalsmithStretch::process` expects.
struct Interleaved {
    float *data;
    int channels;
    struct Channel {
        float *data;
        int channel;
        int stride;
        float &operator[](int i) { return data[(size_t)i * stride + channel]; }
        const float &operator[](int i) const { return data[(size_t)i * stride + channel]; }
    };
    Channel operator[](int channel) { return Channel{data, channel, channels}; }
};

struct KodaStretch {
    signalsmith::stretch::SignalsmithStretch<float> engine;
    int channels;
};

} // namespace

extern "C" {

void *koda_stretch_create(int channels, float sample_rate) {
    auto *s = new KodaStretch();
    s->channels = channels;
    // `splitComputation` spreads each spectral block over the following calls, so the audio
    // callback never gets a CPU spike (costs one extra interval of latency, ~30 ms).
    s->engine.presetDefault(channels, sample_rate, true);
    return s;
}

void koda_stretch_destroy(void *handle) {
    delete static_cast<KodaStretch *>(handle);
}

void koda_stretch_reset(void *handle) {
    static_cast<KodaStretch *>(handle)->engine.reset();
}

int koda_stretch_latency(void *handle) {
    auto *s = static_cast<KodaStretch *>(handle);
    return s->engine.inputLatency() + s->engine.outputLatency();
}

void koda_stretch_set_semitones(void *handle, float semitones, float tonality_limit, int keep_formants) {
    auto *s = static_cast<KodaStretch *>(handle);
    s->engine.setTransposeSemitones(semitones, tonality_limit);
    // Formant compensation keeps a voice's timbre when the key moves (no "chipmunk"/"giant").
    s->engine.setFormantFactor(1.0f, keep_formants != 0);
}

void koda_stretch_process(void *handle, float *input, float *output, int frames) {
    auto *s = static_cast<KodaStretch *>(handle);
    Interleaved in{input, s->channels};
    Interleaved out{output, s->channels};
    s->engine.process(in, frames, out, frames);
}

} // extern "C"
