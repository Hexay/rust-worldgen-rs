//! The kernel source: `erosion.cu` behind a `#define` per constant, each spelled as the bit pattern
//! of the Rust value so NVRTC's literal parsing never enters into it.

use super::super::{
    DISSOLVE_RATE, DT, EVAPORATION_RATE, GRAVITY, MIN_ANGLE, PIPE_AREA, PIPE_LENGTH,
    SEDIMENT_CAPACITY, WATER_FILL_RATE,
};

const KERNELS: &str = include_str!("erosion.cu");

pub(super) fn source() -> String {
    // Same expressions as the CPU kernels, folded by rustc in f32 exactly as they are there.
    let constants: [(&str, f32); 26] = [
        ("DT", DT),
        ("GRAVITY", GRAVITY),
        ("PIPE_LENGTH", PIPE_LENGTH),
        ("DT_PIPE_AREA", DT * PIPE_AREA),
        ("SEDIMENT_CAPACITY", SEDIMENT_CAPACITY),
        ("DT_DISSOLVE", DT * DISSOLVE_RATE),
        ("MIN_ANGLE", MIN_ANGLE),
        ("RAIN_STEP", WATER_FILL_RATE * DT),
        ("EVAPORATION_KEEP", 1.0 - EVAPORATION_RATE * DT),
        ("FLT_MIN_NORMAL", f32::MIN_POSITIVE),
        // mathx::acos_sleef / sin_sleef, literal for literal.
        ("ACOS_C0", 0.4197454825e-1),
        ("ACOS_C1", 0.2424046025e-1),
        ("ACOS_C2", 0.4547423869e-1),
        ("ACOS_C3", 0.7495029271e-1),
        ("ACOS_C4", 0.1666677296e+0),
        ("FRAC_PI_2_F", std::f32::consts::FRAC_PI_2),
        ("PI_F", 3.1415927410125732422),
        ("FRAC_1_PI_F", std::f32::consts::FRAC_1_PI),
        ("PI_A2", 3.140625),
        ("PI_B2", 0.0009670257568359375),
        ("PI_C2", 6.2771141529083251953e-07),
        ("PI_D2", 1.2154201256553420762e-10),
        ("SIN_C0", 2.6083159809786593541503e-06),
        ("SIN_C1", -0.0001981069071916863322258),
        ("SIN_C2", 0.00833307858556509017944336),
        ("SIN_C3", -0.166666597127914428710938),
    ];

    let mut out = String::new();
    for (name, value) in constants {
        out.push_str(&format!("#define {name} (__int_as_float(0x{:08x}))\n", value.to_bits()));
    }
    out.push_str(KERNELS);
    out
}
