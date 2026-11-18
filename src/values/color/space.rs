pub type V3 = (f64, f64, f64);
type M3 = [[f64; 3]; 3];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Space {
    Legacy,
    Hsl,
    Hwb,
    Srgb,
    SrgbLinear,
    DisplayP3,
    DisplayP3Linear,
    A98Rgb,
    ProphotoRgb,
    Rec2020,
    XyzD50,
    XyzD65,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

impl Space {
    pub fn from_predefined(name: &str) -> Option<Space> {
        Some(match name.to_ascii_lowercase().as_str() {
            "srgb" => Space::Srgb,
            "srgb-linear" => Space::SrgbLinear,
            "display-p3" => Space::DisplayP3,
            "display-p3-linear" => Space::DisplayP3Linear,
            "a98-rgb" => Space::A98Rgb,
            "prophoto-rgb" => Space::ProphotoRgb,
            "rec2020" => Space::Rec2020,
            "xyz" | "xyz-d65" => Space::XyzD65,
            "xyz-d50" => Space::XyzD50,
            _ => return None,
        })
    }

    pub fn from_interpolation(name: &str) -> Option<Space> {
        Space::from_predefined(name).or_else(|| {
            Some(match name.to_ascii_lowercase().as_str() {
                "hsl" => Space::Hsl,
                "hwb" => Space::Hwb,
                "lab" => Space::Lab,
                "lch" => Space::Lch,
                "oklab" => Space::Oklab,
                "oklch" => Space::Oklch,
                _ => return None,
            })
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Space::Legacy | Space::Srgb => "srgb",
            Space::Hsl => "hsl",
            Space::Hwb => "hwb",
            Space::SrgbLinear => "srgb-linear",
            Space::DisplayP3 => "display-p3",
            Space::DisplayP3Linear => "display-p3-linear",
            Space::A98Rgb => "a98-rgb",
            Space::ProphotoRgb => "prophoto-rgb",
            Space::Rec2020 => "rec2020",
            Space::XyzD50 => "xyz-d50",
            Space::XyzD65 => "xyz-d65",
            Space::Lab => "lab",
            Space::Lch => "lch",
            Space::Oklab => "oklab",
            Space::Oklch => "oklch",
        }
    }

    pub fn hue_index(self) -> Option<u8> {
        match self {
            Space::Hsl | Space::Hwb => Some(0),
            Space::Lch | Space::Oklch => Some(2),
            _ => None,
        }
    }

    pub fn is_rectangular_rgb(self) -> bool {
        matches!(
            self,
            Space::Legacy
                | Space::Srgb
                | Space::SrgbLinear
                | Space::DisplayP3
                | Space::DisplayP3Linear
                | Space::A98Rgb
                | Space::ProphotoRgb
                | Space::Rec2020
                | Space::XyzD50
                | Space::XyzD65
        )
    }
}

fn mul(m: &M3, v: V3) -> V3 {
    let [[a, b, c], [d, e, f], [g, h, i]] = *m;
    (a * v.0 + b * v.1 + c * v.2, d * v.0 + e * v.1 + f * v.2, g * v.0 + h * v.1 + i * v.2)
}

fn map(v: V3, f: impl Fn(f64) -> f64) -> V3 {
    (f(v.0), f(v.1), f(v.2))
}

fn srgb_to_linear(c: f64) -> f64 {
    let a = c.abs();
    if a <= 0.04045 { c / 12.92 } else { c.signum() * ((a + 0.055) / 1.055).powf(2.4) }
}

fn srgb_from_linear(c: f64) -> f64 {
    let a = c.abs();
    if a > 0.0031308 { c.signum() * (1.055 * a.powf(1.0 / 2.4) - 0.055) } else { 12.92 * c }
}

fn a98_to_linear(c: f64) -> f64 {
    c.signum() * c.abs().powf(563.0 / 256.0)
}

fn a98_from_linear(c: f64) -> f64 {
    c.signum() * c.abs().powf(256.0 / 563.0)
}

fn prophoto_to_linear(c: f64) -> f64 {
    let a = c.abs();
    if a <= 16.0 / 512.0 { c / 16.0 } else { c.signum() * a.powf(1.8) }
}

fn prophoto_from_linear(c: f64) -> f64 {
    let a = c.abs();
    if a >= 1.0 / 512.0 { c.signum() * a.powf(1.0 / 1.8) } else { 16.0 * c }
}

fn rec2020_to_linear(c: f64) -> f64 {
    c.signum() * c.abs().powf(2.4)
}

fn rec2020_from_linear(c: f64) -> f64 {
    c.signum() * c.abs().powf(1.0 / 2.4)
}

const SRGB_TO_XYZ: M3 = [
    [506752.0 / 1228815.0, 87881.0 / 245763.0, 12673.0 / 70218.0],
    [87098.0 / 409605.0, 175762.0 / 245763.0, 12673.0 / 175545.0],
    [7918.0 / 409605.0, 87881.0 / 737289.0, 1001167.0 / 1053270.0],
];
const XYZ_TO_SRGB: M3 = [
    [12831.0 / 3959.0, -329.0 / 214.0, -1974.0 / 3959.0],
    [-851781.0 / 878810.0, 1648619.0 / 878810.0, 36519.0 / 878810.0],
    [705.0 / 12673.0, -2585.0 / 12673.0, 705.0 / 667.0],
];
const P3_TO_XYZ: M3 = [
    [608311.0 / 1250200.0, 189793.0 / 714400.0, 198249.0 / 1000160.0],
    [35783.0 / 156275.0, 247089.0 / 357200.0, 198249.0 / 2500400.0],
    [0.0, 32229.0 / 714400.0, 5220557.0 / 5000800.0],
];
const XYZ_TO_P3: M3 = [
    [446124.0 / 178915.0, -333277.0 / 357830.0, -72051.0 / 178915.0],
    [-14852.0 / 17905.0, 63121.0 / 35810.0, 423.0 / 17905.0],
    [11844.0 / 330415.0, -50337.0 / 660830.0, 316169.0 / 330415.0],
];
const A98_TO_XYZ: M3 = [
    [573536.0 / 994567.0, 263643.0 / 1420810.0, 187206.0 / 994567.0],
    [591459.0 / 1989134.0, 6239551.0 / 9945670.0, 374412.0 / 4972835.0],
    [53769.0 / 1989134.0, 351524.0 / 4972835.0, 4929758.0 / 4972835.0],
];
const XYZ_TO_A98: M3 = [
    [1829569.0 / 896150.0, -506331.0 / 896150.0, -308931.0 / 896150.0],
    [-851781.0 / 878810.0, 1648619.0 / 878810.0, 36519.0 / 878810.0],
    [16779.0 / 1248040.0, -147721.0 / 1248040.0, 1266979.0 / 1248040.0],
];
const PROPHOTO_TO_XYZ_D50: M3 = [
    [0.797_760_489_672_052_3, 0.135_185_837_175_740_3, 0.031_349_349_581_525_8],
    [0.288_071_128_335_131_3, 0.711_843_217_810_811_6, 0.000_085_653_854_057_1],
    [0.0, 0.0, 0.825_104_602_510_460_2],
];
const XYZ_D50_TO_PROPHOTO: M3 = [
    [1.345_798_973_102_416_5, -0.255_608_073_248_668_6, -0.051_110_620_250_303_5],
    [-0.544_630_996_256_350_5, 1.508_167_317_720_767_4, 0.020_535_973_525_997_4],
    [0.0, 0.0, 1.211_968_843_996_334_3],
];
const REC2020_TO_XYZ: M3 = [
    [63426534.0 / 99577255.0, 20160776.0 / 139408157.0, 47086771.0 / 278816314.0],
    [26158966.0 / 99577255.0, 472592308.0 / 697040785.0, 8267143.0 / 139408157.0],
    [0.0, 19567812.0 / 697040785.0, 295819943.0 / 278816314.0],
];
const XYZ_TO_REC2020: M3 = [
    [30757411.0 / 17917100.0, -6372589.0 / 17917100.0, -4539589.0 / 17917100.0],
    [-19765991.0 / 29648200.0, 47925759.0 / 29648200.0, 467509.0 / 29648200.0],
    [792561.0 / 44930125.0, -1921689.0 / 44930125.0, 42328811.0 / 44930125.0],
];
const D65_TO_D50: M3 = [
    [1.047_929_792_544_997, 0.022_946_870_601_609_652, -0.050_192_266_289_205_24],
    [0.029_627_808_770_055_99, 0.990_434_426_753_879_9, -0.017_073_799_063_418_826],
    [-0.009_243_040_646_204_504, 0.015_055_191_490_298_152, 0.751_874_281_428_137_1],
];
const D50_TO_D65: M3 = [
    [0.955_473_421_488_075, -0.023_098_454_948_764_71, 0.063_259_243_200_570_72],
    [-0.028_369_709_333_863_7, 1.009_995_398_081_304_1, 0.021_041_441_191_917_323],
    [0.012_314_014_864_481_998, -0.020_507_649_298_898_964, 1.330_365_926_242_124],
];
const XYZ_TO_LMS: M3 = [
    [0.819_022_437_996_703, 0.361_906_260_052_890_4, -0.128_873_781_520_987_9],
    [0.032_983_653_932_388_5, 0.929_286_861_586_343_4, 0.036_144_666_350_642_4],
    [0.048_177_189_359_624_2, 0.264_239_531_752_730_8, 0.633_547_828_469_430_9],
];
const LMS_TO_OKLAB: M3 = [
    [0.210_454_268_309_314, 0.793_617_774_702_305_4, -0.004_072_043_011_619_3],
    [1.977_998_532_431_168_4, -2.428_592_242_048_58, 0.450_593_709_617_411],
    [0.025_904_042_465_547_8, 0.782_771_712_457_529_6, -0.808_675_754_923_077_4],
];
const OKLAB_TO_LMS: M3 = [
    [1.0, 0.396_337_777_376_174_9, 0.215_803_757_309_913_6],
    [1.0, -0.105_561_345_815_658_6, -0.063_854_172_825_813_3],
    [1.0, -0.089_484_177_529_811_9, -1.291_485_548_019_409_2],
];
const LMS_TO_XYZ: M3 = [
    [1.226_879_875_845_924_3, -0.557_814_994_460_217_1, 0.281_391_045_665_964_7],
    [-0.040_575_745_214_800_8, 1.112_286_803_280_317, -0.071_711_058_065_516_4],
    [-0.076_372_936_674_660_1, -0.421_493_332_402_243_2, 1.586_924_019_836_781_6],
];

const D50_WHITE: V3 = (0.3457 / 0.3585, 1.0, (1.0 - 0.3457 - 0.3585) / 0.3585);
const KAPPA: f64 = 24389.0 / 27.0;
const EPSILON: f64 = 216.0 / 24389.0;

fn xyz_d50_to_lab(v: V3) -> V3 {
    let f = |x: f64| if x > EPSILON { x.cbrt() } else { (KAPPA * x + 16.0) / 116.0 };
    let (x, y, z) = (f(v.0 / D50_WHITE.0), f(v.1 / D50_WHITE.1), f(v.2 / D50_WHITE.2));
    (116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z))
}

fn lab_to_xyz_d50(v: V3) -> V3 {
    let (l, a, b) = v;
    let f1 = (l + 16.0) / 116.0;
    let f0 = a / 500.0 + f1;
    let f2 = f1 - b / 200.0;
    let x = if f0.powi(3) > EPSILON { f0.powi(3) } else { (116.0 * f0 - 16.0) / KAPPA };
    let y = if l > KAPPA * EPSILON { ((l + 16.0) / 116.0).powi(3) } else { l / KAPPA };
    let z = if f2.powi(3) > EPSILON { f2.powi(3) } else { (116.0 * f2 - 16.0) / KAPPA };
    (x * D50_WHITE.0, y * D50_WHITE.1, z * D50_WHITE.2)
}

fn xyz_d65_to_oklab(v: V3) -> V3 {
    mul(&LMS_TO_OKLAB, map(mul(&XYZ_TO_LMS, v), f64::cbrt))
}

fn oklab_to_xyz_d65(v: V3) -> V3 {
    mul(&LMS_TO_XYZ, map(mul(&OKLAB_TO_LMS, v), |c| c * c * c))
}

pub fn to_polar(v: V3) -> V3 {
    let (l, a, b) = v;
    let c = (a * a + b * b).sqrt();
    let mut h = b.atan2(a).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    (l, c, h)
}

pub fn from_polar(v: V3) -> V3 {
    let (l, c, h) = v;
    let r = h.to_radians();
    (l, c * r.cos(), c * r.sin())
}

pub fn hsl_to_srgb(v: V3) -> V3 {
    let (h, s, l) = v;
    let h = h.rem_euclid(360.0);
    let s = s / 100.0;
    let l = l / 100.0;
    let f = |n: f64| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

const HUE_EPSILON: f64 = 1.0 / 100_000.0;

fn srgb_hue(v: V3) -> f64 {
    let (r, g, b) = v;
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if d == 0.0 {
        return f64::NAN;
    }
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h * 60.0
}

pub fn srgb_to_hsl(v: V3) -> V3 {
    let (r, g, b) = v;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (min + max) / 2.0;
    let mut h = srgb_hue(v);
    let mut s = 0.0;
    if max != min {
        s = if l.abs() <= HUE_EPSILON || (1.0 - l).abs() < HUE_EPSILON { 0.0 } else { (max - l) / l.min(1.0 - l) };
    }
    if s < 0.0 {
        h += 180.0;
        s = s.abs();
    }
    if h >= 360.0 {
        h -= 360.0;
    }
    if s <= HUE_EPSILON {
        h = f64::NAN;
        s = 0.0;
    }
    (h, s * 100.0, l * 100.0)
}

pub fn hwb_to_srgb(v: V3) -> V3 {
    let (h, w, b) = v;
    let w = w / 100.0;
    let b = b / 100.0;
    if w + b >= 1.0 {
        let gray = w / (w + b);
        return (gray, gray, gray);
    }
    let rgb = hsl_to_srgb((h, 100.0, 50.0));
    map(rgb, |c| c * (1.0 - w - b) + w)
}

pub fn srgb_to_hwb(v: V3) -> V3 {
    let (r, g, b) = v;
    let white = r.min(g).min(b);
    let black = 1.0 - r.max(g).max(b);
    let h = if white + black >= 1.0 - HUE_EPSILON { f64::NAN } else { srgb_hue(v) };
    (h, white * 100.0, black * 100.0)
}

pub fn to_xyz_d65(space: Space, v: V3) -> V3 {
    match space {
        Space::Legacy | Space::Srgb => mul(&SRGB_TO_XYZ, map(v, srgb_to_linear)),
        Space::Hsl => to_xyz_d65(Space::Srgb, hsl_to_srgb(v)),
        Space::Hwb => to_xyz_d65(Space::Srgb, hwb_to_srgb(v)),
        Space::SrgbLinear => mul(&SRGB_TO_XYZ, v),
        Space::DisplayP3 => mul(&P3_TO_XYZ, map(v, srgb_to_linear)),
        Space::DisplayP3Linear => mul(&P3_TO_XYZ, v),
        Space::A98Rgb => mul(&A98_TO_XYZ, map(v, a98_to_linear)),
        Space::ProphotoRgb => mul(&D50_TO_D65, mul(&PROPHOTO_TO_XYZ_D50, map(v, prophoto_to_linear))),
        Space::Rec2020 => mul(&REC2020_TO_XYZ, map(v, rec2020_to_linear)),
        Space::XyzD65 => v,
        Space::XyzD50 => mul(&D50_TO_D65, v),
        Space::Lab => mul(&D50_TO_D65, lab_to_xyz_d50(v)),
        Space::Lch => mul(&D50_TO_D65, lab_to_xyz_d50(from_polar(v))),
        Space::Oklab => oklab_to_xyz_d65(v),
        Space::Oklch => oklab_to_xyz_d65(from_polar(v)),
    }
}

pub fn from_xyz_d65(space: Space, v: V3) -> V3 {
    match space {
        Space::Legacy | Space::Srgb => map(mul(&XYZ_TO_SRGB, v), srgb_from_linear),
        Space::Hsl => srgb_to_hsl(from_xyz_d65(Space::Srgb, v)),
        Space::Hwb => srgb_to_hwb(from_xyz_d65(Space::Srgb, v)),
        Space::SrgbLinear => mul(&XYZ_TO_SRGB, v),
        Space::DisplayP3 => map(mul(&XYZ_TO_P3, v), srgb_from_linear),
        Space::DisplayP3Linear => mul(&XYZ_TO_P3, v),
        Space::A98Rgb => map(mul(&XYZ_TO_A98, v), a98_from_linear),
        Space::ProphotoRgb => map(mul(&XYZ_D50_TO_PROPHOTO, mul(&D65_TO_D50, v)), prophoto_from_linear),
        Space::Rec2020 => map(mul(&XYZ_TO_REC2020, v), rec2020_from_linear),
        Space::XyzD65 => v,
        Space::XyzD50 => mul(&D65_TO_D50, v),
        Space::Lab => xyz_d50_to_lab(mul(&D65_TO_D50, v)),
        Space::Lch => to_polar(xyz_d50_to_lab(mul(&D65_TO_D50, v))),
        Space::Oklab => xyz_d65_to_oklab(v),
        Space::Oklch => to_polar(xyz_d65_to_oklab(v)),
    }
}

pub fn convert(from: Space, to: Space, v: V3) -> V3 {
    if from == to || (matches!(from, Space::Legacy | Space::Srgb) && matches!(to, Space::Legacy | Space::Srgb)) {
        return v;
    }
    match (from, to) {
        (Space::Legacy | Space::Srgb, Space::Hsl) => return srgb_to_hsl(v),
        (Space::Legacy | Space::Srgb, Space::Hwb) => return srgb_to_hwb(v),
        (Space::Hsl, Space::Legacy | Space::Srgb) => return hsl_to_srgb(v),
        (Space::Hwb, Space::Legacy | Space::Srgb) => return hwb_to_srgb(v),
        (Space::Lab, Space::Lch) | (Space::Oklab, Space::Oklch) => return to_polar(v),
        (Space::Lch, Space::Lab) | (Space::Oklch, Space::Oklab) => return from_polar(v),
        _ => {}
    }
    from_xyz_d65(to, to_xyz_d65(from, v))
}
