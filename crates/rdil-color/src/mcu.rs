//! Material Color Utilities' HCT core, as DIL vendors its C++ port
//! (dil/third_party/mcu, upstream commit 5b3618b1): utils, CAM16 and its viewing
//! conditions, the HCT solver, HCT, contrast, dislike, Lab and the temperature cache.
//! Names follow the library's, in Rust's case. Apache-2.0, as the library is.

#![allow(clippy::excessive_precision)]

use crate::tables::{CRITICAL_PLANES, LINRGB_FROM_SCALED_DISCOUNT, SCALED_DISCOUNT_FROM_LINRGB, Y_FROM_LINRGB};

pub type Argb = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub a: f64,
    pub b: f64,
    pub c: f64,
}

pub const PI: f64 = core::f64::consts::PI;
pub const WHITE_POINT_D65: [f64; 3] = [95.047, 100.0, 108.883];

// ---- utils ----------------------------------------------------------------------------

pub fn red_from_int(argb: Argb) -> i32 {
    ((argb & 0x00ff_0000) >> 16) as i32
}
pub fn green_from_int(argb: Argb) -> i32 {
    ((argb & 0x0000_ff00) >> 8) as i32
}
pub fn blue_from_int(argb: Argb) -> i32 {
    (argb & 0x0000_00ff) as i32
}
pub fn alpha_from_int(argb: Argb) -> i32 {
    ((argb & 0xff00_0000) >> 24) as i32
}

pub fn argb_from_rgb(red: i32, green: i32, blue: i32) -> Argb {
    0xFF00_0000 | (((red & 0xff) as u32) << 16) | (((green & 0xff) as u32) << 8) | ((blue & 0xff) as u32)
}

pub fn argb_from_linrgb(linrgb: Vec3) -> Argb {
    let (r, g, b) = (delinearized(linrgb.a), delinearized(linrgb.b), delinearized(linrgb.c));
    0xFF00_0000 | (((r & 0x0ff) as u32) << 16) | (((g & 0x0ff) as u32) << 8) | ((b & 0x0ff) as u32)
}

pub fn delinearized(rgb_component: f64) -> i32 {
    let normalized = rgb_component / 100.0;
    let delinearized = if normalized <= 0.0031308 { normalized * 12.92 } else { 1.055 * normalized.powf(1.0 / 2.4) - 0.055 };
    ((delinearized * 255.0).round() as i32).clamp(0, 255)
}

pub fn linearized(rgb_component: i32) -> f64 {
    let normalized = f64::from(rgb_component) / 255.0;
    if normalized <= 0.040449936 { normalized / 12.92 * 100.0 } else { ((normalized + 0.055) / 1.055).powf(2.4) * 100.0 }
}

pub fn is_opaque(argb: Argb) -> bool {
    alpha_from_int(argb) == 255
}

pub fn lstar_from_argb(argb: Argb) -> f64 {
    let (red_l, green_l, blue_l) = (linearized(red_from_int(argb)), linearized(green_from_int(argb)), linearized(blue_from_int(argb)));
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    lstar_from_y(y)
}

pub fn y_from_lstar(lstar: f64) -> f64 {
    let ke = 8.0;
    if lstar > ke {
        let cube_root = (lstar + 16.0) / 116.0;
        let cube = cube_root * cube_root * cube_root;
        cube * 100.0
    } else {
        lstar / (24389.0 / 27.0) * 100.0
    }
}

pub fn lstar_from_y(y: f64) -> f64 {
    let e = 216.0 / 24389.0;
    let y_normalized = y / 100.0;
    if y_normalized <= e { (24389.0 / 27.0) * y_normalized } else { 116.0 * y_normalized.powf(1.0 / 3.0) - 16.0 }
}

pub fn sanitize_degrees_int(degrees: i32) -> i32 {
    if degrees < 0 {
        (degrees % 360) + 360
    } else if degrees >= 360 {
        degrees % 360
    } else {
        degrees
    }
}

/// C's fmod: the remainder with the sign of the dividend (Rust's `%` on f64 is the same).
fn fmod(a: f64, b: f64) -> f64 {
    a % b
}

pub fn sanitize_degrees_double(degrees: f64) -> f64 {
    if degrees < 0.0 {
        fmod(degrees, 360.0) + 360.0
    } else if degrees >= 360.0 {
        fmod(degrees, 360.0)
    } else {
        degrees
    }
}

pub fn diff_degrees(a: f64, b: f64) -> f64 {
    180.0 - ((a - b).abs() - 180.0).abs()
}

pub fn rotation_direction(from: f64, to: f64) -> f64 {
    let increasing_difference = sanitize_degrees_double(to - from);
    if increasing_difference <= 180.0 { 1.0 } else { -1.0 }
}

pub fn int_from_lstar(lstar: f64) -> Argb {
    let y = y_from_lstar(lstar);
    let component = delinearized(y);
    argb_from_rgb(component, component, component)
}

pub fn signum(num: f64) -> i32 {
    if num < 0.0 {
        -1
    } else if num == 0.0 {
        0
    } else {
        1
    }
}

pub fn lerp(start: f64, stop: f64, amount: f64) -> f64 {
    (1.0 - amount) * start + amount * stop
}

pub fn matrix_multiply(input: Vec3, matrix: &[[f64; 3]; 3]) -> Vec3 {
    let a = input.a * matrix[0][0] + input.b * matrix[0][1] + input.c * matrix[0][2];
    let b = input.a * matrix[1][0] + input.b * matrix[1][1] + input.c * matrix[1][2];
    let c = input.a * matrix[2][0] + input.b * matrix[2][1] + input.c * matrix[2][2];
    Vec3 { a, b, c }
}

// ---- viewing conditions ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewingConditions {
    pub adapting_luminance: f64,
    pub background_lstar: f64,
    pub surround: f64,
    pub discounting_illuminant: bool,
    pub background_y_to_white_point_y: f64,
    pub aw: f64,
    pub nbb: f64,
    pub ncb: f64,
    pub c: f64,
    pub n_c: f64,
    pub fl: f64,
    pub fl_root: f64,
    pub z: f64,
    pub white_point: [f64; 3],
    pub rgb_d: [f64; 3],
}

/// The library's default frame, as its C++ port writes it out (to nine places).
pub const DEFAULT_VIEWING_CONDITIONS: ViewingConditions = ViewingConditions {
    adapting_luminance: 11.725676537,
    background_lstar: 50.000000000,
    surround: 2.000000000,
    discounting_illuminant: false,
    background_y_to_white_point_y: 0.184186503,
    aw: 29.981000900,
    nbb: 1.016919255,
    ncb: 1.016919255,
    c: 0.689999998,
    n_c: 1.000000000,
    fl: 0.388481468,
    fl_root: 0.789482653,
    z: 1.909169555,
    white_point: [95.047, 100.0, 108.883],
    rgb_d: [1.021177769, 0.986307740, 0.933960497],
};

pub fn create_viewing_conditions(white_point: &[f64; 3], adapting_luminance: f64, background_lstar: f64, surround: f64, discounting_illuminant: bool) -> ViewingConditions {
    let background_lstar_corrected = if background_lstar < 30.0 { 30.0 } else { background_lstar };
    let rgb_w = [
        0.401288 * white_point[0] + 0.650173 * white_point[1] - 0.051461 * white_point[2],
        -0.250268 * white_point[0] + 1.204414 * white_point[1] + 0.045854 * white_point[2],
        -0.002079 * white_point[0] + 0.048952 * white_point[1] + 0.953127 * white_point[2],
    ];
    let f = 0.8 + (surround / 10.0);
    let c = if f >= 0.9 { lerp(0.59, 0.69, (f - 0.9) * 10.0) } else { lerp(0.525, 0.59, (f - 0.8) * 10.0) };
    let mut d = if discounting_illuminant { 1.0 } else { f * (1.0 - ((1.0 / 3.6) * ((-adapting_luminance - 42.0) / 92.0).exp())) };
    d = if d > 1.0 {
        1.0
    } else if d < 0.0 {
        0.0
    } else {
        d
    };
    let nc = f;
    let rgb_d = [(d * (100.0 / rgb_w[0]) + 1.0 - d), (d * (100.0 / rgb_w[1]) + 1.0 - d), (d * (100.0 / rgb_w[2]) + 1.0 - d)];
    let k = 1.0 / (5.0 * adapting_luminance + 1.0);
    let k4 = k * k * k * k;
    let k4f = 1.0 - k4;
    let fl = (k4 * adapting_luminance) + (0.1 * k4f * k4f * (5.0 * adapting_luminance).powf(1.0 / 3.0));
    let fl_root = fl.powf(0.25);
    let n = y_from_lstar(background_lstar_corrected) / white_point[1];
    let z = 1.48 + n.sqrt();
    let nbb = 0.725 / n.powf(0.2);
    let ncb = nbb;
    let f3 = [(fl * rgb_d[0] * rgb_w[0] / 100.0).powf(0.42), (fl * rgb_d[1] * rgb_w[1] / 100.0).powf(0.42), (fl * rgb_d[2] * rgb_w[2] / 100.0).powf(0.42)];
    let rgb_a = [400.0 * f3[0] / (f3[0] + 27.13), 400.0 * f3[1] / (f3[1] + 27.13), 400.0 * f3[2] / (f3[2] + 27.13)];
    let aw = (40.0 * rgb_a[0] + 20.0 * rgb_a[1] + rgb_a[2]) / 20.0 * nbb;
    ViewingConditions {
        adapting_luminance,
        background_lstar: background_lstar_corrected,
        surround,
        discounting_illuminant,
        background_y_to_white_point_y: n,
        aw,
        nbb,
        ncb,
        c,
        n_c: nc,
        fl,
        fl_root,
        z,
        white_point: *white_point,
        rgb_d,
    }
}

pub fn default_with_background_lstar(background_lstar: f64) -> ViewingConditions {
    create_viewing_conditions(&WHITE_POINT_D65, 200.0 / PI * y_from_lstar(50.0) / 100.0, background_lstar, 2.0, false)
}

// ---- CAM16 ----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cam {
    pub hue: f64,
    pub chroma: f64,
    pub j: f64,
    pub q: f64,
    pub m: f64,
    pub s: f64,
    pub jstar: f64,
    pub astar: f64,
    pub bstar: f64,
}

/// From the cone responses after chromatic adaptation: CAM16's correlates (the part
/// CamFromIntAndViewingConditions and CamFromXyzAndViewingConditions share, written out
/// in each in the library).
fn cam_from_rgb_c(r_c: f64, g_c: f64, b_c: f64, vc: &ViewingConditions) -> Cam {
    let (r_d, g_d, b_d) = (vc.rgb_d[0] * r_c, vc.rgb_d[1] * g_c, vc.rgb_d[2] * b_c);
    let r_af = (vc.fl * r_d.abs() / 100.0).powf(0.42);
    let g_af = (vc.fl * g_d.abs() / 100.0).powf(0.42);
    let b_af = (vc.fl * b_d.abs() / 100.0).powf(0.42);
    let r_a = f64::from(signum(r_d)) * 400.0 * r_af / (r_af + 27.13);
    let g_a = f64::from(signum(g_d)) * 400.0 * g_af / (g_af + 27.13);
    let b_a = f64::from(signum(b_d)) * 400.0 * b_af / (b_af + 27.13);
    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    let u = (20.0 * r_a + 20.0 * g_a + 21.0 * b_a) / 20.0;
    let p2 = (40.0 * r_a + 20.0 * g_a + b_a) / 20.0;
    let radians = b.atan2(a);
    let degrees = radians * 180.0 / PI;
    let hue = sanitize_degrees_double(degrees);
    let hue_radians = hue * PI / 180.0;
    let ac = p2 * vc.nbb;
    let j = 100.0 * (ac / vc.aw).powf(vc.c * vc.z);
    let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;
    let hue_prime = if hue < 20.14 { hue + 360.0 } else { hue };
    let e_hue = 0.25 * ((hue_prime * PI / 180.0 + 2.0).cos() + 3.8);
    let p1 = 50000.0 / 13.0 * e_hue * vc.n_c * vc.ncb;
    let t = p1 * (a * a + b * b).sqrt() / (u + 0.305);
    let alpha = t.powf(0.9) * (1.64 - 0.29f64.powf(vc.background_y_to_white_point_y)).powf(0.73);
    let c = alpha * (j / 100.0).sqrt();
    let m = c * vc.fl_root;
    let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();
    let jstar = (1.0 + 100.0 * 0.007) * j / (1.0 + 0.007 * j);
    let mstar = 1.0 / 0.0228 * (1.0 + 0.0228 * m).ln();
    let astar = mstar * hue_radians.cos();
    let bstar = mstar * hue_radians.sin();
    Cam { hue, chroma: c, j, q, m, s, jstar, astar, bstar }
}

pub fn cam_from_int_and_viewing_conditions(argb: Argb, vc: &ViewingConditions) -> Cam {
    let (red_l, green_l, blue_l) = (linearized(red_from_int(argb)), linearized(green_from_int(argb)), linearized(blue_from_int(argb)));
    let x = 0.41233895 * red_l + 0.35762064 * green_l + 0.18051042 * blue_l;
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    let z = 0.01932141 * red_l + 0.11916382 * green_l + 0.95034478 * blue_l;
    cam_from_xyz_and_viewing_conditions(x, y, z, vc)
}

pub fn cam_from_int(argb: Argb) -> Cam {
    cam_from_int_and_viewing_conditions(argb, &DEFAULT_VIEWING_CONDITIONS)
}

pub fn cam_from_xyz_and_viewing_conditions(x: f64, y: f64, z: f64, vc: &ViewingConditions) -> Cam {
    let r_c = 0.401288 * x + 0.650173 * y - 0.051461 * z;
    let g_c = -0.250268 * x + 1.204414 * y + 0.045854 * z;
    let b_c = -0.002079 * x + 0.048952 * y + 0.953127 * z;
    cam_from_rgb_c(r_c, g_c, b_c, vc)
}

pub fn cam_from_jch_and_viewing_conditions(j: f64, c: f64, h: f64, vc: &ViewingConditions) -> Cam {
    let q = (4.0 / vc.c) * (j / 100.0).sqrt() * (vc.aw + 4.0) * vc.fl_root;
    let m = c * vc.fl_root;
    let alpha = c / (j / 100.0).sqrt();
    let s = 50.0 * ((alpha * vc.c) / (vc.aw + 4.0)).sqrt();
    let hue_radians = h * PI / 180.0;
    let jstar = (1.0 + 100.0 * 0.007) * j / (1.0 + 0.007 * j);
    let mstar = 1.0 / 0.0228 * (1.0 + 0.0228 * m).ln();
    Cam { hue: h, chroma: c, j, q, m, s, jstar, astar: mstar * hue_radians.cos(), bstar: mstar * hue_radians.sin() }
}

pub fn cam_from_ucs_and_viewing_conditions(jstar: f64, astar: f64, bstar: f64, vc: &ViewingConditions) -> Cam {
    let (a, b) = (astar, bstar);
    let m = (a * a + b * b).sqrt();
    let m_2 = ((m * 0.0228).exp() - 1.0) / 0.0228;
    let c = m_2 / vc.fl_root;
    let mut h = b.atan2(a) * (180.0 / PI);
    if h < 0.0 {
        h += 360.0;
    }
    let j = jstar / (1.0 - (jstar - 100.0) * 0.007);
    cam_from_jch_and_viewing_conditions(j, c, h, vc)
}

pub fn int_from_cam_and_viewing_conditions(cam: Cam, vc: &ViewingConditions) -> Argb {
    let alpha = if cam.chroma == 0.0 || cam.j == 0.0 { 0.0 } else { cam.chroma / (cam.j / 100.0).sqrt() };
    let t = (alpha / (1.64 - 0.29f64.powf(vc.background_y_to_white_point_y)).powf(0.73)).powf(1.0 / 0.9);
    let h_rad = cam.hue * PI / 180.0;
    let e_hue = 0.25 * ((h_rad + 2.0).cos() + 3.8);
    let ac = vc.aw * (cam.j / 100.0).powf(1.0 / vc.c / vc.z);
    let p1 = e_hue * (50000.0 / 13.0) * vc.n_c * vc.ncb;
    let p2 = ac / vc.nbb;
    let (h_sin, h_cos) = (h_rad.sin(), h_rad.cos());
    let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
    let (a, b) = (gamma * h_cos, gamma * h_sin);
    let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
    let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
    let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
    let back = |x: f64| f64::from(signum(x)) * (100.0 / vc.fl) * f64::max(0.0, (27.13 * x.abs()) / (400.0 - x.abs())).powf(1.0 / 0.42);
    let (r_c, g_c, b_c) = (back(r_a), back(g_a), back(b_a));
    let (r_x, g_x, b_x) = (r_c / vc.rgb_d[0], g_c / vc.rgb_d[1], b_c / vc.rgb_d[2]);
    let x = 1.86206786 * r_x - 1.01125463 * g_x + 0.14918677 * b_x;
    let y = 0.38752654 * r_x + 0.62144744 * g_x - 0.00897398 * b_x;
    let z = -0.01584150 * r_x - 0.03412294 * g_x + 1.04996444 * b_x;
    let r_l = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g_l = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b_l = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    argb_from_rgb(delinearized(r_l), delinearized(g_l), delinearized(b_l))
}

pub fn int_from_cam(cam: Cam) -> Argb {
    int_from_cam_and_viewing_conditions(cam, &DEFAULT_VIEWING_CONDITIONS)
}

pub fn cam_distance(a: Cam, b: Cam) -> f64 {
    let (d_j, d_a, d_b) = (a.jstar - b.jstar, a.astar - b.astar, a.bstar - b.bstar);
    let d_e_prime = (d_j * d_j + d_a * d_a + d_b * d_b).sqrt();
    1.41 * d_e_prime.powf(0.63)
}

pub fn int_from_hcl(hue: f64, chroma: f64, lstar: f64) -> Argb {
    solve_to_int(hue, chroma, lstar)
}

// ---- the HCT solver -------------------------------------------------------------------------

fn sanitize_radians(angle: f64) -> f64 {
    fmod(angle + PI * 8.0, PI * 2.0)
}

fn true_delinearized(rgb_component: f64) -> f64 {
    let normalized = rgb_component / 100.0;
    let delinearized = if normalized <= 0.0031308 { normalized * 12.92 } else { 1.055 * normalized.powf(1.0 / 2.4) - 0.055 };
    delinearized * 255.0
}

fn chromatic_adaptation(component: f64) -> f64 {
    let af = component.abs().powf(0.42);
    f64::from(signum(component)) * 400.0 * af / (af + 27.13)
}

fn hue_of(linrgb: Vec3) -> f64 {
    let scaled_discount = matrix_multiply(linrgb, &SCALED_DISCOUNT_FROM_LINRGB);
    let (r_a, g_a, b_a) = (chromatic_adaptation(scaled_discount.a), chromatic_adaptation(scaled_discount.b), chromatic_adaptation(scaled_discount.c));
    let a = (11.0 * r_a + -12.0 * g_a + b_a) / 11.0;
    let b = (r_a + g_a - 2.0 * b_a) / 9.0;
    b.atan2(a)
}

fn are_in_cyclic_order(a: f64, b: f64, c: f64) -> bool {
    sanitize_radians(b - a) < sanitize_radians(c - a)
}

fn intercept(source: f64, mid: f64, target: f64) -> f64 {
    (mid - source) / (target - source)
}

fn lerp_point(source: Vec3, t: f64, target: Vec3) -> Vec3 {
    Vec3 { a: source.a + (target.a - source.a) * t, b: source.b + (target.b - source.b) * t, c: source.c + (target.c - source.c) * t }
}

fn get_axis(v: Vec3, axis: usize) -> f64 {
    match axis {
        0 => v.a,
        1 => v.b,
        2 => v.c,
        _ => -1.0,
    }
}

fn set_coordinate(source: Vec3, coordinate: f64, target: Vec3, axis: usize) -> Vec3 {
    let t = intercept(get_axis(source, axis), coordinate, get_axis(target, axis));
    lerp_point(source, t, target)
}

fn is_bounded(x: f64) -> bool {
    (0.0..=100.0).contains(&x)
}

fn nth_vertex(y: f64, n: i32) -> Vec3 {
    let (k_r, k_g, k_b) = (Y_FROM_LINRGB[0], Y_FROM_LINRGB[1], Y_FROM_LINRGB[2]);
    let coord_a = if n % 4 <= 1 { 0.0 } else { 100.0 };
    let coord_b = if n % 2 == 0 { 0.0 } else { 100.0 };
    let none = Vec3 { a: -1.0, b: -1.0, c: -1.0 };
    if n < 4 {
        let (g, b) = (coord_a, coord_b);
        let r = (y - g * k_g - b * k_b) / k_r;
        if is_bounded(r) { Vec3 { a: r, b: g, c: b } } else { none }
    } else if n < 8 {
        let (b, r) = (coord_a, coord_b);
        let g = (y - r * k_r - b * k_b) / k_g;
        if is_bounded(g) { Vec3 { a: r, b: g, c: b } } else { none }
    } else {
        let (r, g) = (coord_a, coord_b);
        let b = (y - r * k_r - g * k_g) / k_b;
        if is_bounded(b) { Vec3 { a: r, b: g, c: b } } else { none }
    }
}

fn bisect_to_segment(y: f64, target_hue: f64) -> [Vec3; 2] {
    let mut left = Vec3 { a: -1.0, b: -1.0, c: -1.0 };
    let mut right = left;
    let (mut left_hue, mut right_hue) = (0.0, 0.0);
    let (mut initialized, mut uncut) = (false, true);
    for n in 0..12 {
        let mid = nth_vertex(y, n);
        if mid.a < 0.0 {
            continue;
        }
        let mid_hue = hue_of(mid);
        if !initialized {
            (left, right, left_hue, right_hue, initialized) = (mid, mid, mid_hue, mid_hue, true);
            continue;
        }
        if uncut || are_in_cyclic_order(left_hue, mid_hue, right_hue) {
            uncut = false;
            if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                (right, right_hue) = (mid, mid_hue);
            } else {
                (left, left_hue) = (mid, mid_hue);
            }
        }
    }
    let _ = right_hue;
    [left, right]
}

fn midpoint(a: Vec3, b: Vec3) -> Vec3 {
    Vec3 { a: (a.a + b.a) / 2.0, b: (a.b + b.b) / 2.0, c: (a.c + b.c) / 2.0 }
}

fn critical_plane_below(x: f64) -> i32 {
    (x - 0.5).floor() as i32
}

fn critical_plane_above(x: f64) -> i32 {
    (x - 0.5).ceil() as i32
}

fn bisect_to_limit(y: f64, target_hue: f64) -> Vec3 {
    let [mut left, mut right] = bisect_to_segment(y, target_hue);
    let mut left_hue = hue_of(left);
    for axis in 0..3 {
        if get_axis(left, axis) != get_axis(right, axis) {
            let (mut l_plane, mut r_plane);
            if get_axis(left, axis) < get_axis(right, axis) {
                l_plane = critical_plane_below(true_delinearized(get_axis(left, axis)));
                r_plane = critical_plane_above(true_delinearized(get_axis(right, axis)));
            } else {
                l_plane = critical_plane_above(true_delinearized(get_axis(left, axis)));
                r_plane = critical_plane_below(true_delinearized(get_axis(right, axis)));
            }
            for _ in 0..8 {
                if (r_plane - l_plane).abs() <= 1 {
                    break;
                }
                let m_plane = ((f64::from(l_plane) + f64::from(r_plane)) / 2.0).floor() as i32;
                let mid_plane_coordinate = CRITICAL_PLANES[m_plane as usize];
                let mid = set_coordinate(left, mid_plane_coordinate, right, axis);
                let mid_hue = hue_of(mid);
                if are_in_cyclic_order(left_hue, target_hue, mid_hue) {
                    right = mid;
                    r_plane = m_plane;
                } else {
                    left = mid;
                    left_hue = mid_hue;
                    l_plane = m_plane;
                }
            }
        }
    }
    midpoint(left, right)
}

fn inverse_chromatic_adaptation(adapted: f64) -> f64 {
    let adapted_abs = adapted.abs();
    let base = f64::max(0.0, 27.13 * adapted_abs / (400.0 - adapted_abs));
    f64::from(signum(adapted)) * base.powf(1.0 / 0.42)
}

fn find_result_by_j(hue_radians: f64, chroma: f64, y: f64) -> Argb {
    let mut j = y.sqrt() * 11.0;
    let vc = DEFAULT_VIEWING_CONDITIONS;
    let t_inner_coeff = 1.0 / (1.64 - 0.29f64.powf(vc.background_y_to_white_point_y)).powf(0.73);
    let e_hue = 0.25 * ((hue_radians + 2.0).cos() + 3.8);
    let p1 = e_hue * (50000.0 / 13.0) * vc.n_c * vc.ncb;
    let (h_sin, h_cos) = (hue_radians.sin(), hue_radians.cos());
    for iteration_round in 0..5 {
        let j_normalized = j / 100.0;
        let alpha = if chroma == 0.0 || j == 0.0 { 0.0 } else { chroma / j_normalized.sqrt() };
        let t = (alpha * t_inner_coeff).powf(1.0 / 0.9);
        let ac = vc.aw * j_normalized.powf(1.0 / vc.c / vc.z);
        let p2 = ac / vc.nbb;
        let gamma = 23.0 * (p2 + 0.305) * t / (23.0 * p1 + 11.0 * t * h_cos + 108.0 * t * h_sin);
        let (a, b) = (gamma * h_cos, gamma * h_sin);
        let r_a = (460.0 * p2 + 451.0 * a + 288.0 * b) / 1403.0;
        let g_a = (460.0 * p2 - 891.0 * a - 261.0 * b) / 1403.0;
        let b_a = (460.0 * p2 - 220.0 * a - 6300.0 * b) / 1403.0;
        let scaled = Vec3 { a: inverse_chromatic_adaptation(r_a), b: inverse_chromatic_adaptation(g_a), c: inverse_chromatic_adaptation(b_a) };
        let linrgb = matrix_multiply(scaled, &LINRGB_FROM_SCALED_DISCOUNT);
        if linrgb.a < 0.0 || linrgb.b < 0.0 || linrgb.c < 0.0 {
            return 0;
        }
        let fnj = Y_FROM_LINRGB[0] * linrgb.a + Y_FROM_LINRGB[1] * linrgb.b + Y_FROM_LINRGB[2] * linrgb.c;
        if fnj <= 0.0 {
            return 0;
        }
        if iteration_round == 4 || (fnj - y).abs() < 0.002 {
            if linrgb.a > 100.01 || linrgb.b > 100.01 || linrgb.c > 100.01 {
                return 0;
            }
            return argb_from_linrgb(linrgb);
        }
        j -= (fnj - y) * j / (2.0 * fnj);
    }
    0
}

/// The colour of this hue, chroma and tone, or the nearest the sRGB gamut has.
pub fn solve_to_int(hue_degrees: f64, chroma: f64, lstar: f64) -> Argb {
    if chroma < 0.0001 || lstar < 0.0001 || lstar > 99.9999 {
        return int_from_lstar(lstar);
    }
    let hue_degrees = sanitize_degrees_double(hue_degrees);
    let hue_radians = hue_degrees / 180.0 * PI;
    let y = y_from_lstar(lstar);
    let exact_answer = find_result_by_j(hue_radians, chroma, y);
    if exact_answer != 0 {
        return exact_answer;
    }
    argb_from_linrgb(bisect_to_limit(y, hue_radians))
}

pub fn solve_to_cam(hue_degrees: f64, chroma: f64, lstar: f64) -> Cam {
    cam_from_int(solve_to_int(hue_degrees, chroma, lstar))
}

// ---- HCT ------------------------------------------------------------------------------------

/// Hue, chroma and tone: CAM16's hue and chroma, and L*.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hct {
    hue: f64,
    chroma: f64,
    tone: f64,
    argb: Argb,
}

impl Hct {
    pub fn new(hue: f64, chroma: f64, tone: f64) -> Hct {
        Hct::from_argb(solve_to_int(hue, chroma, tone))
    }

    pub fn from_argb(argb: Argb) -> Hct {
        let cam = cam_from_int(argb);
        Hct { hue: cam.hue, chroma: cam.chroma, tone: lstar_from_argb(argb), argb }
    }

    pub fn hue(&self) -> f64 {
        self.hue
    }
    pub fn chroma(&self) -> f64 {
        self.chroma
    }
    pub fn tone(&self) -> f64 {
        self.tone
    }
    pub fn to_int(&self) -> Argb {
        self.argb
    }
    pub fn set_hue(&mut self, new_hue: f64) {
        *self = Hct::from_argb(solve_to_int(new_hue, self.chroma, self.tone));
    }
    pub fn set_chroma(&mut self, new_chroma: f64) {
        *self = Hct::from_argb(solve_to_int(self.hue, new_chroma, self.tone));
    }
    pub fn set_tone(&mut self, new_tone: f64) {
        *self = Hct::from_argb(solve_to_int(self.hue, self.chroma, new_tone));
    }
}

// ---- contrast -------------------------------------------------------------------------------

const CONTRAST_RATIO_EPSILON: f64 = 0.04;
const LUMINANCE_GAMUT_MAP_TOLERANCE: f64 = 0.4;

pub fn ratio_of_ys(y1: f64, y2: f64) -> f64 {
    let lighter = if y1 > y2 { y1 } else { y2 };
    let darker = if lighter == y2 { y1 } else { y2 };
    (lighter + 5.0) / (darker + 5.0)
}

pub fn ratio_of_tones(tone_a: f64, tone_b: f64) -> f64 {
    ratio_of_ys(y_from_lstar(tone_a.clamp(0.0, 100.0)), y_from_lstar(tone_b.clamp(0.0, 100.0)))
}

/// A tone that many times lighter (as a contrast ratio), or -1 when there is none.
pub fn lighter(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let dark_y = y_from_lstar(tone);
    let light_y = ratio * (dark_y + 5.0) - 5.0;
    let real_contrast = ratio_of_ys(light_y, dark_y);
    let delta = (real_contrast - ratio).abs();
    if real_contrast < ratio && delta > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let value = lstar_from_y(light_y) + LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

pub fn darker(tone: f64, ratio: f64) -> f64 {
    if !(0.0..=100.0).contains(&tone) {
        return -1.0;
    }
    let light_y = y_from_lstar(tone);
    let dark_y = ((light_y + 5.0) / ratio) - 5.0;
    let real_contrast = ratio_of_ys(light_y, dark_y);
    let delta = (real_contrast - ratio).abs();
    if real_contrast < ratio && delta > CONTRAST_RATIO_EPSILON {
        return -1.0;
    }
    let value = lstar_from_y(dark_y) - LUMINANCE_GAMUT_MAP_TOLERANCE;
    if !(0.0..=100.0).contains(&value) {
        return -1.0;
    }
    value
}

pub fn lighter_unsafe(tone: f64, ratio: f64) -> f64 {
    let safe = lighter(tone, ratio);
    if safe < 0.0 { 100.0 } else { safe }
}

pub fn darker_unsafe(tone: f64, ratio: f64) -> f64 {
    let safe = darker(tone, ratio);
    if safe < 0.0 { 0.0 } else { safe }
}

// ---- dislike --------------------------------------------------------------------------------

/// The yellow-greens people dislike (dark, saturated, round 90..111).
pub fn is_disliked(hct: Hct) -> bool {
    let rounded_hue = hct.hue().round();
    let hue_passes = (90.0..=111.0).contains(&rounded_hue);
    let chroma_passes = hct.chroma().round() > 16.0;
    let tone_passes = hct.tone().round() < 65.0;
    hue_passes && chroma_passes && tone_passes
}

pub fn fix_if_disliked(hct: Hct) -> Hct {
    if is_disliked(hct) { Hct::new(hct.hue(), hct.chroma(), 70.0) } else { hct }
}

// ---- Lab --------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
}

pub fn lab_from_int(argb: Argb) -> Lab {
    let (red_l, green_l, blue_l) = (linearized(red_from_int(argb)), linearized(green_from_int(argb)), linearized(blue_from_int(argb)));
    let x = 0.41233895 * red_l + 0.35762064 * green_l + 0.18051042 * blue_l;
    let y = 0.2126 * red_l + 0.7152 * green_l + 0.0722 * blue_l;
    let z = 0.01932141 * red_l + 0.11916382 * green_l + 0.95034478 * blue_l;
    let e = 216.0 / 24389.0;
    let kappa = 24389.0 / 27.0;
    let f = |n: f64| if n > e { n.powf(1.0 / 3.0) } else { (kappa * n + 16.0) / 116.0 };
    let (fy, fx, fz) = (f(y / WHITE_POINT_D65[1]), f(x / WHITE_POINT_D65[0]), f(z / WHITE_POINT_D65[2]));
    Lab { l: 116.0 * fy - 16.0, a: 500.0 * (fx - fy), b: 200.0 * (fy - fz) }
}

// ---- the temperature cache ------------------------------------------------------------------

/// Warm and cool colours for one input (the library's TemperatureCache): its complement
/// and its analogous colours. Keyed by hue as the library's `std::map<Hct, double>` is
/// (Hct's `<` compares hues only).
pub struct TemperatureCache {
    input: Hct,
    complement: Option<Hct>,
    hcts_by_temp: Option<Vec<Hct>>,
    hcts_by_hue: Option<Vec<Hct>>,
    /// (hue, temperature), sorted by hue: one entry a hue, the last written wins
    temps_by_hct: Option<Vec<(f64, f64)>>,
}

impl TemperatureCache {
    pub fn new(input: Hct) -> TemperatureCache {
        TemperatureCache { input, complement: None, hcts_by_temp: None, hcts_by_hue: None, temps_by_hct: None }
    }

    fn temp_of(&mut self, hct: Hct) -> f64 {
        let temps = self.temps_by_hct();
        match temps.binary_search_by(|e| e.0.total_cmp(&hct.hue())) {
            Ok(i) => temps[i].1,
            // (std::map::at throws; every Hct asked for was put in)
            Err(_) => 0.0,
        }
    }

    pub fn complement(&mut self) -> Hct {
        if let Some(c) = self.complement {
            return c;
        }
        let coldest = self.coldest();
        let warmest = self.warmest();
        let (coldest_hue, coldest_temp) = (coldest.hue(), self.temp_of(coldest));
        let (warmest_hue, warmest_temp) = (warmest.hue(), self.temp_of(warmest));
        let range = warmest_temp - coldest_temp;
        let start_is_coldest_to_warmest = Self::is_between(self.input.hue(), coldest_hue, warmest_hue);
        let start_hue = if start_is_coldest_to_warmest { warmest_hue } else { coldest_hue };
        let end_hue = if start_is_coldest_to_warmest { coldest_hue } else { warmest_hue };
        let direction_of_rotation = 1.0;
        let mut smallest_error = 1000.0;
        let hues = self.hcts_by_hue();
        let mut answer = hues[self.input.hue().round() as usize];
        let input = self.input;
        let complement_relative_temp = 1.0 - self.relative_temperature(input);
        let mut hue_addend = 0.0;
        while hue_addend <= 360.0 {
            let hue = sanitize_degrees_double(start_hue + direction_of_rotation * hue_addend);
            hue_addend += 1.0;
            if !Self::is_between(hue, start_hue, end_hue) {
                continue;
            }
            let possible_answer = hues[hue.round() as usize];
            let relative_temp = (self.temp_of(possible_answer) - coldest_temp) / range;
            let error = (complement_relative_temp - relative_temp).abs();
            if error < smallest_error {
                smallest_error = error;
                answer = possible_answer;
            }
        }
        self.complement = Some(answer);
        answer
    }

    pub fn analogous_colors(&mut self, count: i32, divisions: i32) -> Vec<Hct> {
        let start_hue = self.input.hue().round() as i32;
        let hues = self.hcts_by_hue();
        let start_hct = hues[start_hue as usize];
        let mut last_temp = self.relative_temperature(start_hct);
        let mut all_colors = vec![start_hct];
        let mut absolute_total_temp_delta = 0.0;
        for i in 0..360 {
            let hct = hues[sanitize_degrees_int(start_hue + i) as usize];
            let temp = self.relative_temperature(hct);
            absolute_total_temp_delta += (temp - last_temp).abs();
            last_temp = temp;
        }
        let mut hue_addend = 1;
        let temp_step = absolute_total_temp_delta / f64::from(divisions);
        let mut total_temp_delta = 0.0;
        last_temp = self.relative_temperature(start_hct);
        while all_colors.len() < divisions as usize {
            let hct = hues[sanitize_degrees_int(start_hue + hue_addend) as usize];
            let temp = self.relative_temperature(hct);
            total_temp_delta += (temp - last_temp).abs();
            let mut desired = all_colors.len() as f64 * temp_step;
            let mut index_satisfied = total_temp_delta >= desired;
            let mut index_addend = 1;
            while index_satisfied && all_colors.len() < divisions as usize {
                all_colors.push(hct);
                desired = (all_colors.len() + index_addend) as f64 * temp_step;
                index_satisfied = total_temp_delta >= desired;
                index_addend += 1;
            }
            last_temp = temp;
            hue_addend += 1;
            if hue_addend > 360 {
                while all_colors.len() < divisions as usize {
                    all_colors.push(hct);
                }
                break;
            }
        }
        let mut answers = vec![self.input];
        let ccw_count = ((f64::from(count) - 1.0) / 2.0).floor() as i32;
        let n = all_colors.len() as i32;
        for i in 1..(ccw_count + 1) {
            let mut index = -i;
            while index < 0 {
                index += n;
            }
            if index >= n {
                index %= n;
            }
            answers.insert(0, all_colors[index as usize]);
        }
        let cw_count = count - ccw_count - 1;
        for i in 1..(cw_count + 1) {
            let mut index = i as usize;
            if index >= all_colors.len() {
                index %= all_colors.len();
            }
            answers.push(all_colors[index]);
        }
        answers
    }

    pub fn relative_temperature(&mut self, hct: Hct) -> f64 {
        let (warmest, coldest) = (self.warmest(), self.coldest());
        let range = self.temp_of(warmest) - self.temp_of(coldest);
        let difference_from_coldest = self.temp_of(hct) - self.temp_of(coldest);
        if range == 0.0 {
            return 0.5;
        }
        difference_from_coldest / range
    }

    pub fn raw_temperature(color: Hct) -> f64 {
        let lab = lab_from_int(color.to_int());
        let hue = sanitize_degrees_double(lab.b.atan2(lab.a) * 180.0 / PI);
        let chroma = lab.a.hypot(lab.b);
        -0.5 + 0.02 * chroma.powf(1.07) * (sanitize_degrees_double(hue - 50.0) * PI / 180.0).cos()
    }

    fn coldest(&mut self) -> Hct {
        self.hcts_by_temp()[0]
    }

    fn warmest(&mut self) -> Hct {
        let v = self.hcts_by_temp();
        v[v.len() - 1]
    }

    fn hcts_by_hue(&mut self) -> Vec<Hct> {
        if let Some(v) = &self.hcts_by_hue {
            return v.clone();
        }
        let mut hcts = Vec::with_capacity(361);
        let mut hue = 0.0;
        while hue <= 360.0 {
            hcts.push(Hct::new(hue, self.input.chroma(), self.input.tone()));
            hue += 1.0;
        }
        self.hcts_by_hue = Some(hcts.clone());
        hcts
    }

    fn hcts_by_temp(&mut self) -> Vec<Hct> {
        if let Some(v) = &self.hcts_by_temp {
            return v.clone();
        }
        let mut hcts = self.hcts_by_hue();
        hcts.push(self.input);
        let temps = self.temps_by_hct();
        let at = |h: &Hct| temps.binary_search_by(|e| e.0.total_cmp(&h.hue())).map_or(0.0, |i| temps[i].1);
        hcts.sort_by(|a, b| at(a).total_cmp(&at(b)));
        self.hcts_by_temp = Some(hcts.clone());
        hcts
    }

    fn temps_by_hct(&mut self) -> Vec<(f64, f64)> {
        if let Some(v) = &self.temps_by_hct {
            return v.clone();
        }
        let mut all = self.hcts_by_hue();
        all.push(self.input);
        let mut temps: Vec<(f64, f64)> = Vec::new();
        for hct in all {
            let t = Self::raw_temperature(hct);
            match temps.binary_search_by(|e| e.0.total_cmp(&hct.hue())) {
                Ok(i) => temps[i].1 = t,
                Err(i) => temps.insert(i, (hct.hue(), t)),
            }
        }
        self.temps_by_hct = Some(temps.clone());
        temps
    }

    fn is_between(angle: f64, a: f64, b: f64) -> bool {
        if a < b {
            return a <= angle && angle <= b;
        }
        a <= angle || angle <= b
    }
}
