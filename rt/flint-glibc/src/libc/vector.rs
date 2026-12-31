//! libmvec: math on several numbers at once, which compilers use for loops under -ffast-math.
//! Each function takes and returns whole vector registers; here every lane goes through the
//! ordinary function, so the results are the same as one at a time.

use super::math;

/// Functions that otherwise come only with errno.
mod plain {
    use super::math;
    use crate::libc::{mathx, num};

    macro_rules! single {
        ($($name:ident $f:path;)*) => { $(
            pub fn $name(x: f32) -> f32 {
                $f(x.into()) as f32
            }
        )* };
    }
    single! {
        acosf math::acos_;
        acoshf math::acosh;
        asinf math::asin_;
        atanhf math::atanh;
        cosf math::cos;
        coshf math::cosh;
        exp10f math::exp10;
        exp2f math::exp2_;
        expf math::exp;
        expm1f math::expm1_;
        log10f math::log10_;
        log1pf math::log1p_;
        log2f math::log2_;
        logf math::log;
        sinf math::sin;
        sinhf math::sinh;
        tanf math::tan_;
    }
    pub fn erf(x: f64) -> f64 {
        mathx::quietly(num::erf, x)
    }
    pub fn erfc(x: f64) -> f64 {
        mathx::quietly(num::erfc, x)
    }
    pub fn erff(x: f32) -> f32 {
        mathx::quietly(num::erf, x)
    }
    pub fn erfcf(x: f32) -> f32 {
        mathx::quietly(num::erfc, x)
    }
}

/// Store the vector registers the arguments can be in, let Rust work on them in memory, and load
/// the first one again.
macro_rules! vector {
    (b, $name:ident, $body:path) => {
        vector!(@ $name, $body, "movups", "xmm", "16", "32", "48", "64");
    };
    (c, $name:ident, $body:path) => {
        vector!(@ $name, $body, "vmovups", "ymm", "32", "64", "96", "128");
    };
    (d, $name:ident, $body:path) => {
        vector!(@ $name, $body, "vmovups", "ymm", "32", "64", "96", "128");
    };
    (e, $name:ident, $body:path) => {
        vector!(@ $name, $body, "vmovups", "zmm", "64", "128", "192", "256");
    };
    (@ $name:ident, $body:path, $mov:literal, $r:literal, $a:literal, $b:literal, $c:literal, $d:literal) => {
        #[unsafe(naked)]
        #[no_mangle]
        unsafe extern "C" fn $name() {
            core::arch::naked_asm!(
                "push rbp",
                "mov rbp, rsp",
                "sub rsp, 384",
                "and rsp, -64",
                concat!($mov, " [rsp], ", $r, "0"),
                concat!($mov, " [rsp + ", $a, "], ", $r, "1"),
                concat!($mov, " [rsp + ", $b, "], ", $r, "2"),
                concat!($mov, " [rsp + ", $c, "], ", $r, "3"),
                concat!($mov, " [rsp + ", $d, "], ", $r, "4"),
                "mov rdi, rsp",
                "call {f}",
                concat!($mov, " ", $r, "0, [rsp]"),
                "leave",
                "ret",
                f = sym $body
            );
        }
    };
}
macro_rules! one {
    ($isa:tt, $t:ty, $n:literal: $($name:ident $f:path;)*) => { $(const _: () = {
        unsafe extern "C" fn body(v: *mut [$t; $n]) {
            *v = (*v).map(|x| $f(x));
        }
        vector!($isa, $name, body);
    };)* };
}
macro_rules! two {
    ($isa:tt, $t:ty, $n:literal: $($name:ident $f:path;)*) => { $(const _: () = {
        unsafe extern "C" fn body(v: *mut [$t; $n]) {
            let y = *v.add(1);
            let mut i = 0;
            *v = (*v).map(|x| {
                i += 1;
                $f(x, y[i - 1])
            });
        }
        vector!($isa, $name, body);
    };)* };
}
/// sincos stores its results through two vectors of pointers.
macro_rules! sincos {
    ($isa:tt, $t:ty, $n:literal: $($name:ident $f:path;)*) => { $(const _: () = {
        unsafe extern "C" fn body(v: *mut [$t; $n]) {
            let p = v.add(1).cast::<[*mut $t; $n]>();
            for (i, x) in (*v).into_iter().enumerate() {
                $f(x, (*p)[i], (*p.add(1))[i]);
            }
        }
        vector!($isa, $name, body);
    };)* };
}

one! { b, f32, 4:
    _ZGVbN4v_acosf plain::acosf;
    _ZGVbN4v_acoshf plain::acoshf;
    _ZGVbN4v_asinf plain::asinf;
    _ZGVbN4v_asinhf math::asinhf;
    _ZGVbN4v_atanf math::atanf;
    _ZGVbN4v_atanhf plain::atanhf;
    _ZGVbN4v_cbrtf math::cbrtf;
    _ZGVbN4v_cosf plain::cosf;
    _ZGVbN4v_coshf plain::coshf;
    _ZGVbN4v_erfcf plain::erfcf;
    _ZGVbN4v_erff plain::erff;
    _ZGVbN4v_exp10f plain::exp10f;
    _ZGVbN4v_exp2f plain::exp2f;
    _ZGVbN4v_expf plain::expf;
    _ZGVbN4v_expm1f plain::expm1f;
    _ZGVbN4v_log10f plain::log10f;
    _ZGVbN4v_log1pf plain::log1pf;
    _ZGVbN4v_log2f plain::log2f;
    _ZGVbN4v_logf plain::logf;
    _ZGVbN4v_sinf plain::sinf;
    _ZGVbN4v_sinhf plain::sinhf;
    _ZGVbN4v_tanf plain::tanf;
    _ZGVbN4v_tanhf math::tanhf;
}
sincos! { b, f32, 4:
    _ZGVbN4vvv_sincosf math::sincosf;
}
two! { b, f32, 4:
    _ZGVbN4vv_atan2f math::atan2f;
    _ZGVbN4vv_hypotf math::hypotf;
    _ZGVbN4vv_powf math::powf;
}
one! { b, f64, 2:
    _ZGVbN2v_acos math::acos;
    _ZGVbN2v_acosh math::acosh;
    _ZGVbN2v_asin math::asin;
    _ZGVbN2v_asinh math::asinh;
    _ZGVbN2v_atan math::atan;
    _ZGVbN2v_atanh math::atanh;
    _ZGVbN2v_cbrt math::cbrt;
    _ZGVbN2v_cos math::cos;
    _ZGVbN2v_cosh math::cosh;
    _ZGVbN2v_erf plain::erf;
    _ZGVbN2v_erfc plain::erfc;
    _ZGVbN2v_exp math::exp;
    _ZGVbN2v_exp10 math::exp10;
    _ZGVbN2v_exp2 math::exp2;
    _ZGVbN2v_expm1 math::expm1;
    _ZGVbN2v_log math::log;
    _ZGVbN2v_log10 math::log10;
    _ZGVbN2v_log1p math::log1p;
    _ZGVbN2v_log2 math::log2;
    _ZGVbN2v_sin math::sin;
    _ZGVbN2v_sinh math::sinh;
    _ZGVbN2v_tan math::tan;
    _ZGVbN2v_tanh math::tanh;
}
sincos! { b, f64, 2:
    _ZGVbN2vvv_sincos math::sincos;
}
two! { b, f64, 2:
    _ZGVbN2vv_atan2 math::atan2;
    _ZGVbN2vv_hypot math::hypot;
    _ZGVbN2vv_pow math::pow;
}
one! { c, f32, 8:
    _ZGVcN8v_acosf plain::acosf;
    _ZGVcN8v_acoshf plain::acoshf;
    _ZGVcN8v_asinf plain::asinf;
    _ZGVcN8v_asinhf math::asinhf;
    _ZGVcN8v_atanf math::atanf;
    _ZGVcN8v_atanhf plain::atanhf;
    _ZGVcN8v_cbrtf math::cbrtf;
    _ZGVcN8v_cosf plain::cosf;
    _ZGVcN8v_coshf plain::coshf;
    _ZGVcN8v_erfcf plain::erfcf;
    _ZGVcN8v_erff plain::erff;
    _ZGVcN8v_exp10f plain::exp10f;
    _ZGVcN8v_exp2f plain::exp2f;
    _ZGVcN8v_expf plain::expf;
    _ZGVcN8v_expm1f plain::expm1f;
    _ZGVcN8v_log10f plain::log10f;
    _ZGVcN8v_log1pf plain::log1pf;
    _ZGVcN8v_log2f plain::log2f;
    _ZGVcN8v_logf plain::logf;
    _ZGVcN8v_sinf plain::sinf;
    _ZGVcN8v_sinhf plain::sinhf;
    _ZGVcN8v_tanf plain::tanf;
    _ZGVcN8v_tanhf math::tanhf;
}
sincos! { c, f32, 8:
    _ZGVcN8vvv_sincosf math::sincosf;
}
two! { c, f32, 8:
    _ZGVcN8vv_atan2f math::atan2f;
    _ZGVcN8vv_hypotf math::hypotf;
    _ZGVcN8vv_powf math::powf;
}
one! { c, f64, 4:
    _ZGVcN4v_acos math::acos;
    _ZGVcN4v_acosh math::acosh;
    _ZGVcN4v_asin math::asin;
    _ZGVcN4v_asinh math::asinh;
    _ZGVcN4v_atan math::atan;
    _ZGVcN4v_atanh math::atanh;
    _ZGVcN4v_cbrt math::cbrt;
    _ZGVcN4v_cos math::cos;
    _ZGVcN4v_cosh math::cosh;
    _ZGVcN4v_erf plain::erf;
    _ZGVcN4v_erfc plain::erfc;
    _ZGVcN4v_exp math::exp;
    _ZGVcN4v_exp10 math::exp10;
    _ZGVcN4v_exp2 math::exp2;
    _ZGVcN4v_expm1 math::expm1;
    _ZGVcN4v_log math::log;
    _ZGVcN4v_log10 math::log10;
    _ZGVcN4v_log1p math::log1p;
    _ZGVcN4v_log2 math::log2;
    _ZGVcN4v_sin math::sin;
    _ZGVcN4v_sinh math::sinh;
    _ZGVcN4v_tan math::tan;
    _ZGVcN4v_tanh math::tanh;
}
sincos! { c, f64, 4:
    _ZGVcN4vvv_sincos math::sincos;
}
two! { c, f64, 4:
    _ZGVcN4vv_atan2 math::atan2;
    _ZGVcN4vv_hypot math::hypot;
    _ZGVcN4vv_pow math::pow;
}
one! { d, f32, 8:
    _ZGVdN8v_acosf plain::acosf;
    _ZGVdN8v_acoshf plain::acoshf;
    _ZGVdN8v_asinf plain::asinf;
    _ZGVdN8v_asinhf math::asinhf;
    _ZGVdN8v_atanf math::atanf;
    _ZGVdN8v_atanhf plain::atanhf;
    _ZGVdN8v_cbrtf math::cbrtf;
    _ZGVdN8v_cosf plain::cosf;
    _ZGVdN8v_coshf plain::coshf;
    _ZGVdN8v_erfcf plain::erfcf;
    _ZGVdN8v_erff plain::erff;
    _ZGVdN8v_exp10f plain::exp10f;
    _ZGVdN8v_exp2f plain::exp2f;
    _ZGVdN8v_expf plain::expf;
    _ZGVdN8v_expm1f plain::expm1f;
    _ZGVdN8v_log10f plain::log10f;
    _ZGVdN8v_log1pf plain::log1pf;
    _ZGVdN8v_log2f plain::log2f;
    _ZGVdN8v_logf plain::logf;
    _ZGVdN8v_sinf plain::sinf;
    _ZGVdN8v_sinhf plain::sinhf;
    _ZGVdN8v_tanf plain::tanf;
    _ZGVdN8v_tanhf math::tanhf;
}
sincos! { d, f32, 8:
    _ZGVdN8vvv_sincosf math::sincosf;
}
two! { d, f32, 8:
    _ZGVdN8vv_atan2f math::atan2f;
    _ZGVdN8vv_hypotf math::hypotf;
    _ZGVdN8vv_powf math::powf;
}
one! { d, f64, 4:
    _ZGVdN4v_acos math::acos;
    _ZGVdN4v_acosh math::acosh;
    _ZGVdN4v_asin math::asin;
    _ZGVdN4v_asinh math::asinh;
    _ZGVdN4v_atan math::atan;
    _ZGVdN4v_atanh math::atanh;
    _ZGVdN4v_cbrt math::cbrt;
    _ZGVdN4v_cos math::cos;
    _ZGVdN4v_cosh math::cosh;
    _ZGVdN4v_erf plain::erf;
    _ZGVdN4v_erfc plain::erfc;
    _ZGVdN4v_exp math::exp;
    _ZGVdN4v_exp10 math::exp10;
    _ZGVdN4v_exp2 math::exp2;
    _ZGVdN4v_expm1 math::expm1;
    _ZGVdN4v_log math::log;
    _ZGVdN4v_log10 math::log10;
    _ZGVdN4v_log1p math::log1p;
    _ZGVdN4v_log2 math::log2;
    _ZGVdN4v_sin math::sin;
    _ZGVdN4v_sinh math::sinh;
    _ZGVdN4v_tan math::tan;
    _ZGVdN4v_tanh math::tanh;
}
sincos! { d, f64, 4:
    _ZGVdN4vvv_sincos math::sincos;
}
two! { d, f64, 4:
    _ZGVdN4vv_atan2 math::atan2;
    _ZGVdN4vv_hypot math::hypot;
    _ZGVdN4vv_pow math::pow;
}
one! { e, f32, 16:
    _ZGVeN16v_acosf plain::acosf;
    _ZGVeN16v_acoshf plain::acoshf;
    _ZGVeN16v_asinf plain::asinf;
    _ZGVeN16v_asinhf math::asinhf;
    _ZGVeN16v_atanf math::atanf;
    _ZGVeN16v_atanhf plain::atanhf;
    _ZGVeN16v_cbrtf math::cbrtf;
    _ZGVeN16v_cosf plain::cosf;
    _ZGVeN16v_coshf plain::coshf;
    _ZGVeN16v_erfcf plain::erfcf;
    _ZGVeN16v_erff plain::erff;
    _ZGVeN16v_exp10f plain::exp10f;
    _ZGVeN16v_exp2f plain::exp2f;
    _ZGVeN16v_expf plain::expf;
    _ZGVeN16v_expm1f plain::expm1f;
    _ZGVeN16v_log10f plain::log10f;
    _ZGVeN16v_log1pf plain::log1pf;
    _ZGVeN16v_log2f plain::log2f;
    _ZGVeN16v_logf plain::logf;
    _ZGVeN16v_sinf plain::sinf;
    _ZGVeN16v_sinhf plain::sinhf;
    _ZGVeN16v_tanf plain::tanf;
    _ZGVeN16v_tanhf math::tanhf;
}
sincos! { e, f32, 16:
    _ZGVeN16vvv_sincosf math::sincosf;
}
two! { e, f32, 16:
    _ZGVeN16vv_atan2f math::atan2f;
    _ZGVeN16vv_hypotf math::hypotf;
    _ZGVeN16vv_powf math::powf;
}
one! { e, f64, 8:
    _ZGVeN8v_acos math::acos;
    _ZGVeN8v_acosh math::acosh;
    _ZGVeN8v_asin math::asin;
    _ZGVeN8v_asinh math::asinh;
    _ZGVeN8v_atan math::atan;
    _ZGVeN8v_atanh math::atanh;
    _ZGVeN8v_cbrt math::cbrt;
    _ZGVeN8v_cos math::cos;
    _ZGVeN8v_cosh math::cosh;
    _ZGVeN8v_erf plain::erf;
    _ZGVeN8v_erfc plain::erfc;
    _ZGVeN8v_exp math::exp;
    _ZGVeN8v_exp10 math::exp10;
    _ZGVeN8v_exp2 math::exp2;
    _ZGVeN8v_expm1 math::expm1;
    _ZGVeN8v_log math::log;
    _ZGVeN8v_log10 math::log10;
    _ZGVeN8v_log1p math::log1p;
    _ZGVeN8v_log2 math::log2;
    _ZGVeN8v_sin math::sin;
    _ZGVeN8v_sinh math::sinh;
    _ZGVeN8v_tan math::tan;
    _ZGVeN8v_tanh math::tanh;
}
sincos! { e, f64, 8:
    _ZGVeN8vvv_sincos math::sincos;
}
two! { e, f64, 8:
    _ZGVeN8vv_atan2 math::atan2;
    _ZGVeN8vv_hypot math::hypot;
    _ZGVeN8vv_pow math::pow;
}
