// The CPU kernels of `../kernels.rs`, `../kernels/transport.rs` and `../water.rs`, one thread per cell.
// Every float op is an explicitly rounded intrinsic so nothing can contract into an FMA whatever the
// flags say; the constants are #defined ahead of this file from the Rust literals (see source.rs).
// `active`/`wet` are the freeze's per-row column intervals, (0, res) on every row without it.

#define ADD __fadd_rn
#define SUB __fsub_rn
#define MUL __fmul_rn
#define DIV __fdiv_rn
#define SQRT __fsqrt_rn

// Unity's math.min/max: compare-select whose NaN case returns x. Never fminf/fmaxf.
__device__ __forceinline__ float umin(float x, float y) { return (isnan(y) || x < y) ? x : y; }
__device__ __forceinline__ float umax(float x, float y) { return (isnan(y) || x > y) ? x : y; }
__device__ __forceinline__ float uclamp(float x, float lo, float hi) { return umax(lo, umin(hi, x)); }

__device__ __forceinline__ float ftz(float x) {
    if (fabsf(x) < FLT_MIN_NORMAL) return signbit(x) ? -0.0f : 0.0f;
    return x;
}

__device__ __forceinline__ float mulsign(float x, float sign) { return sign < 0.0f ? -x : x; }

// C# `(int)f` as cvttss2si: integer-indefinite outside i32.
__device__ __forceinline__ int float2int(float v) {
    return (v >= -2147483648.0f && v < 2147483648.0f) ? __float2int_rz(v) : (int)0x80000000;
}

__device__ float acos_sleef(float d) {
    float a = fabsf(d);
    bool near = a < 0.5f;
    float x2 = near ? MUL(d, d) : MUL(SUB(1.0f, a), 0.5f);
    float x = near ? a : SQRT(x2);
    if (a == 1.0f) x = 0.0f;

    float u = ACOS_C0;
    u = ADD(MUL(u, x2), ACOS_C1);
    u = ADD(MUL(u, x2), ACOS_C2);
    u = ADD(MUL(u, x2), ACOS_C3);
    u = ADD(MUL(u, x2), ACOS_C4);
    u = MUL(u, MUL(x2, x));

    float y = SUB(FRAC_PI_2_F, ADD(mulsign(x, d), mulsign(u, d)));
    x = ADD(x, u);
    float r = near ? y : MUL(x, 2.0f);
    return (!near && d < 0.0f) ? SUB(PI_F, r) : r;
}

__device__ float sin_sleef(float d) {
    float q = rintf(MUL(d, FRAC_1_PI_F));
    float x = ADD(MUL(q, -PI_A2), d);
    x = ADD(MUL(q, -PI_B2), x);
    x = ADD(MUL(q, -PI_C2), x);
    x = ADD(MUL(q, -PI_D2), x);

    float s = MUL(x, x);
    if (__float2int_rz(q) & 1) x = -x;

    float u = SIN_C0;
    u = ADD(MUL(u, s), SIN_C1);
    u = ADD(MUL(u, s), SIN_C2);
    u = ADD(MUL(u, s), SIN_C3);
    return ADD(MUL(s, MUL(u, x)), x);
}

__device__ __forceinline__ bool cell(unsigned n, unsigned res, const uint2* cols, unsigned* x, unsigned* z, bool* live) {
    unsigned i = blockIdx.x * blockDim.x + threadIdx.x;
    if (i >= n) return false;
    *z = i / res;
    *x = i - *z * res;
    uint2 c = cols[*z];
    *live = *x >= c.x && *x < c.y;
    return true;
}

// evaporate, then fill_ocean + rain: `turnover` in water.rs, or either half alone.
extern "C" __global__ void water_turn(float* water, const float* height, const unsigned char* ocean,
                                      const uint2* wet, unsigned res, unsigned n, int evaporate,
                                      int refill, float level) {
    unsigned x, z;
    bool live;
    if (!cell(n, res, wet, &x, &z, &live) || !live) return;
    unsigned i = z * res + x;
    float w = water[i];
    if (evaporate) w = MUL(w, EVAPORATION_KEEP);
    if (refill) {
        if (ocean[i]) w = SUB(level, height[i]);
        w = ADD(w, RAIN_STEP);
    }
    water[i] = w;
}

extern "C" __global__ void output_flux(float4* flux, const float* height, const float* water,
                                       const uint2* active, unsigned res, unsigned n, float cell_area) {
    unsigned x, z;
    bool live;
    if (!cell(n, res, active, &x, &z, &live) || !live) return;
    unsigned i = z * res + x;
    if (x == 0 || z == 0 || x == res - 1 || z == res - 1) {
        flux[i] = make_float4(0.0f, 0.0f, 0.0f, 0.0f);
        return;
    }
    float w = water[i];
    float surface = ADD(height[i], w);
    unsigned nb[4] = {i - 1, i + 1, i + res, i - res};
    float4 f = flux[i];
    float carried[4] = {f.x, f.y, f.z, f.w};
    float up[4];
#pragma unroll
    for (int k = 0; k < 4; k++) {
        float other = ADD(height[nb[k]], water[nb[k]]);
        float pressure = DIV(MUL(GRAVITY, SUB(surface, other)), PIPE_LENGTH);
        up[k] = umax(0.0f, ADD(carried[k], MUL(DT_PIPE_AREA, pressure)));
    }
    float total = ADD(ADD(up[0], up[1]), ADD(up[2], up[3]));
    float scale = umin(1.0f, DIV(MUL(w, cell_area), MUL(total, DT)));
    flux[i] = make_float4(ftz(MUL(up[0], scale)), ftz(MUL(up[1], scale)), ftz(MUL(up[2], scale)),
                          ftz(MUL(up[3], scale)));
}

__device__ float angle_at(const float* h, unsigned x, unsigned z, unsigned res, float norm_y) {
    unsigned below = res * (z - 1);
    unsigned above = res * (z + 1);
    float dx = MUL(SUB(h[below + x + 1], h[below + x - 1]), -0.5f);
    float dz = MUL(SUB(h[above + x - 1], h[below + x - 1]), -0.5f);
    float len = ADD(ADD(MUL(dx, dx), MUL(norm_y, norm_y)), MUL(dz, dz));
    float s = DIV(1.0f, SQRT(len));
    float n0 = MUL(dx, s), n1 = MUL(norm_y, s), n2 = MUL(dz, s);
    float squared = ADD(ADD(MUL(n0, n0), MUL(n1, n1)), MUL(n2, n2));
    float up_dot = MUL(n1, DIV(1.0f, SQRT(squared)));
    return acos_sleef(uclamp(DIV(up_dot, squared), -1.0f, 1.0f));
}

// adjust_water_by_flux, calculate_angles and erode_and_deposit for one cell — the fused sweep of
// passes.rs minus the flux, which needs a barrier before its neighbours read it.
extern "C" __global__ void sweep(const float4* flux, float* water, float2* velocity, float* sediment,
                                 float* height_dst, const float* height, const float* min_height,
                                 float* angle_out, const uint2* active, unsigned res, unsigned n,
                                 float inv_cell_area, float norm_y, int materialise) {
    unsigned x, z;
    bool live;
    if (!cell(n, res, active, &x, &z, &live)) return;
    unsigned i = z * res + x;
    bool interior = x != 0 && z != 0 && x != res - 1 && z != res - 1;
    float angle = 0.0f;
    if (interior && (live || materialise)) angle = angle_at(height, x, z, res, norm_y);
    if (materialise) angle_out[i] = angle;
    if (!live) return;

    float w = water[i];
    float2 v = velocity[i];
    if (interior) {
        float4 out = flux[i];
        float outflow = ADD(ADD(out.x, out.y), ADD(out.z, out.w));
        float from_left = flux[i - 1].y;
        float from_right = flux[i + 1].x;
        float from_up = flux[i + res].w;
        float from_down = flux[i - res].z;
        float inflow = ADD(ADD(ADD(from_left, from_right), from_up), from_down);
        float net = MUL(DT, SUB(inflow, outflow));
        float d0 = MUL(SUB(ADD(SUB(from_left, out.x), out.y), from_right), 0.5f);
        float d1 = MUL(SUB(ADD(SUB(from_up, out.z), out.w), from_down), 0.5f);
        w = ADD(w, MUL(net, inv_cell_area));
        v.x = ADD(v.x, MUL(d0, DT));
        v.y = ADD(v.y, MUL(d1, DT));
    } else {
        v = make_float2(0.0f, 0.0f);
    }
    velocity[i] = v;

    float slope = umax(MIN_ANGLE, angle);
    float speed = SQRT(ADD(MUL(v.x, v.x), MUL(v.y, v.y)));
    float capacity = MUL(MUL(SEDIMENT_CAPACITY, sin_sleef(slope)), speed);
    float t = uclamp(DIV(SUB(w, 0.0f), SUB(10.0f, 0.0f)), 0.0f, 1.0f);
    float depth_damping = SUB(1.0f, MUL(MUL(t, t), SUB(3.0f, MUL(2.0f, t))));
    float carried = sediment[i];

    float step = MUL(MUL(DT_DISSOLVE, SUB(capacity, carried)), depth_damping);
    float change = MUL(capacity > carried ? 1.0f : -1.0f, step);
    change = umax(change, 0.0f);

    float before = height[i];
    float after = umax(SUB(before, change), min_height[i]);
    change = SUB(after, SUB(before, change));

    height_dst[i] = after;
    sediment[i] = ADD(carried, change);
    water[i] = ADD(w, change);
}

extern "C" __global__ void transport(float* sediment, const float* source, const float2* velocity,
                                     const uint2* active, unsigned res, unsigned n) {
    unsigned x, z;
    bool live;
    if (!cell(n, res, active, &x, &z, &live) || !live) return;
    unsigned i = z * res + x;
    float2 v = velocity[i];
    int top = (int)res - 1;
    int sx = min(max(float2int(SUB(__uint2float_rn(x), MUL(DT, v.x))), 0), top);
    int sz = min(max(float2int(SUB(__uint2float_rn(z), MUL(DT, v.y))), 0), top);
    sediment[i] = source[(unsigned)sz * res + (unsigned)sx];
}
