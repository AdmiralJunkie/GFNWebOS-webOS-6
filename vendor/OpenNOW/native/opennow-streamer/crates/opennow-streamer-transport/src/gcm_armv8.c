/* gfn-webos: AES-GCM with the ARMv8 AES and PMULL instructions, for 32-bit userlands.
 *
 * The TVs run 32-bit programs on 64-bit processors that have these instructions, and neither
 * RustCrypto nor ring uses them there. Callers must have checked that the processor has both.
 *
 * GHASH is computed as POLYVAL over byte-reversed blocks (RFC 8452, appendix A), which needs no bit
 * reversal, and four blocks share each reduction. */

#include <arm_neon.h>
#include <stddef.h>
#include <stdint.h>
#include <string.h>

struct gcm_key {
    uint8x16_t round[15];
    uint8x16_t h[4]; /* H, H^2, H^3 and H^4 */
    uint32_t rounds, unused[3];
};

_Static_assert(sizeof(struct gcm_key) == 320, "gcm.rs reserves 320 bytes");

static uint32_t sub_word(uint32_t word) {
    /* With four equal columns, the row shift of AESE changes nothing. */
    uint8x16_t state = vaeseq_u8(vreinterpretq_u8_u32(vdupq_n_u32(word)), vdupq_n_u8(0));
    return vgetq_lane_u32(vreinterpretq_u32_u8(state), 0);
}

static void expand_key(struct gcm_key *key, const uint8_t *bytes, uint32_t length) {
    uint32_t words[60];
    uint32_t count = length / 4, total, rcon = 1;
    key->rounds = count + 6;
    total = 4 * (key->rounds + 1);
    memcpy(words, bytes, length);
    for (uint32_t i = count; i < total; i++) {
        uint32_t word = words[i - 1];
        if (i % count == 0) {
            word = sub_word(word);
            word = ((word >> 8) | (word << 24)) ^ rcon;
            rcon = (rcon << 1) ^ ((rcon >> 7) * 0x11b);
        } else if (count == 8 && i % count == 4) {
            word = sub_word(word);
        }
        words[i] = words[i - count] ^ word;
    }
    for (uint32_t i = 0; i <= key->rounds; i++) key->round[i] = vreinterpretq_u8_u32(vld1q_u32(words + 4 * i));
}

static inline uint8x16_t encrypt_block(const struct gcm_key *key, uint8x16_t block) {
    uint32_t last = key->rounds;
    for (uint32_t i = 0; i < last - 1; i++) block = vaesmcq_u8(vaeseq_u8(block, key->round[i]));
    return veorq_u8(vaeseq_u8(block, key->round[last - 1]), key->round[last]);
}

static inline uint64x2_t reversed(uint8x16_t block) {
    block = vrev64q_u8(block);
    return vreinterpretq_u64_u8(vextq_u8(block, block, 8));
}

static inline uint64x2_t mul64(uint64x1_t a, uint64x1_t b) {
    return vreinterpretq_u64_p128(
        vmull_p64(vget_lane_p64(vreinterpret_p64_u64(a), 0), vget_lane_p64(vreinterpret_p64_u64(b), 0)));
}

struct product {
    uint64x2_t low, middle, high;
};

static inline void add_product(struct product *sum, uint64x2_t a, uint8x16_t power) {
    uint64x2_t b = vreinterpretq_u64_u8(power);
    sum->low = veorq_u64(sum->low, mul64(vget_low_u64(a), vget_low_u64(b)));
    sum->high = veorq_u64(sum->high, mul64(vget_high_u64(a), vget_high_u64(b)));
    sum->middle = veorq_u64(sum->middle, mul64(vget_low_u64(a), vget_high_u64(b)));
    sum->middle = veorq_u64(sum->middle, mul64(vget_high_u64(a), vget_low_u64(b)));
}

static inline uint64x2_t reduce(const struct product *sum) {
    const uint64x1_t poly = vcreate_u64(0xc200000000000000ull);
    const uint64x2_t zero = vdupq_n_u64(0);
    uint64x2_t low = veorq_u64(sum->low, vextq_u64(zero, sum->middle, 1));
    uint64x2_t high = veorq_u64(sum->high, vextq_u64(sum->middle, zero, 1));
    low = veorq_u64(vextq_u64(low, low, 1), mul64(vget_low_u64(low), poly));
    low = veorq_u64(vextq_u64(low, low, 1), mul64(vget_low_u64(low), poly));
    return veorq_u64(high, low);
}

static inline uint64x2_t multiply(uint64x2_t a, uint8x16_t power) {
    struct product sum = {vdupq_n_u64(0), vdupq_n_u64(0), vdupq_n_u64(0)};
    add_product(&sum, a, power);
    return reduce(&sum);
}

static uint64x2_t hash(const struct gcm_key *key, uint64x2_t state, const uint8_t *data, size_t length) {
    while (length >= 64) {
        struct product sum = {vdupq_n_u64(0), vdupq_n_u64(0), vdupq_n_u64(0)};
        add_product(&sum, veorq_u64(state, reversed(vld1q_u8(data))), key->h[3]);
        add_product(&sum, reversed(vld1q_u8(data + 16)), key->h[2]);
        add_product(&sum, reversed(vld1q_u8(data + 32)), key->h[1]);
        add_product(&sum, reversed(vld1q_u8(data + 48)), key->h[0]);
        state = reduce(&sum);
        data += 64;
        length -= 64;
    }
    while (length > 0) {
        uint8_t block[16] = {0};
        size_t part = length < 16 ? length : 16;
        memcpy(block, data, part);
        state = multiply(veorq_u64(state, reversed(vld1q_u8(block))), key->h[0]);
        data += part;
        length -= part;
    }
    return state;
}

static inline uint8x16_t counter_block(uint8x16_t iv, uint32_t counter) {
    return vreinterpretq_u8_u32(vsetq_lane_u32(__builtin_bswap32(counter), vreinterpretq_u32_u8(iv), 3));
}

void gfn_gcm_init(struct gcm_key *key, const uint8_t *bytes, uint32_t length) {
    expand_key(key, bytes, length);
    /* H times x: POLYVAL's field is GHASH's with the bits reversed, one place further on. */
    uint64x2_t h = reversed(encrypt_block(key, vdupq_n_u8(0)));
    uint64_t low = vgetq_lane_u64(h, 0), high = vgetq_lane_u64(h, 1);
    uint64_t carry = 0 - (high >> 63);
    high = (high << 1) | (low >> 63);
    low <<= 1;
    h = vcombine_u64(vcreate_u64(low ^ (carry & 1)), vcreate_u64(high ^ (carry & 0xc200000000000000ull)));
    key->h[0] = vreinterpretq_u8_u64(h);
    for (int i = 1; i < 4; i++) {
        h = multiply(h, key->h[0]);
        key->h[i] = vreinterpretq_u8_u64(h);
    }
}

/* Decrypts `data` in place and writes the tag its ciphertext should have had. */
void gfn_gcm_open(const struct gcm_key *key, const uint8_t iv_bytes[12], const uint8_t *aad, size_t aad_length,
                  uint8_t *data, size_t length, uint8_t tag[16]) {
    uint8_t iv_block[16] = {0};
    memcpy(iv_block, iv_bytes, 12);
    const uint8x16_t iv = vld1q_u8(iv_block);
    uint32_t counter = 2;

    uint64x2_t state = hash(key, vdupq_n_u64(0), aad, aad_length);
    state = hash(key, state, data, length);
    uint64x2_t lengths = vcombine_u64(vcreate_u64((uint64_t)length * 8), vcreate_u64((uint64_t)aad_length * 8));
    state = multiply(veorq_u64(state, lengths), key->h[0]);
    uint8x16_t sum = vreinterpretq_u8_u64(vextq_u64(state, state, 1));
    vst1q_u8(tag, veorq_u8(vrev64q_u8(sum), encrypt_block(key, counter_block(iv, 1))));

    const uint32_t last = key->rounds;
    while (length >= 64) {
        uint8x16_t a = counter_block(iv, counter), b = counter_block(iv, counter + 1);
        uint8x16_t c = counter_block(iv, counter + 2), d = counter_block(iv, counter + 3);
        for (uint32_t i = 0; i < last - 1; i++) {
            const uint8x16_t round = key->round[i];
            a = vaesmcq_u8(vaeseq_u8(a, round));
            b = vaesmcq_u8(vaeseq_u8(b, round));
            c = vaesmcq_u8(vaeseq_u8(c, round));
            d = vaesmcq_u8(vaeseq_u8(d, round));
        }
        const uint8x16_t round = key->round[last - 1], end = key->round[last];
        vst1q_u8(data, veorq_u8(vld1q_u8(data), veorq_u8(vaeseq_u8(a, round), end)));
        vst1q_u8(data + 16, veorq_u8(vld1q_u8(data + 16), veorq_u8(vaeseq_u8(b, round), end)));
        vst1q_u8(data + 32, veorq_u8(vld1q_u8(data + 32), veorq_u8(vaeseq_u8(c, round), end)));
        vst1q_u8(data + 48, veorq_u8(vld1q_u8(data + 48), veorq_u8(vaeseq_u8(d, round), end)));
        counter += 4;
        data += 64;
        length -= 64;
    }
    while (length > 0) {
        uint8_t stream[16];
        size_t part = length < 16 ? length : 16;
        vst1q_u8(stream, encrypt_block(key, counter_block(iv, counter++)));
        for (size_t i = 0; i < part; i++) data[i] ^= stream[i];
        data += part;
        length -= part;
    }
}
