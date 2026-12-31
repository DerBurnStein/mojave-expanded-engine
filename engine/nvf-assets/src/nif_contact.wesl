// [design] The torn contact edge between a rigid model and the landscape (NVF_CONTACT_EDGE,
// the mesh-terrain blend's contact shape `edge`; nif_contact.rs has the CPU statement of
// every function here and its tests). The other contact shapes fade the landscape's surface
// evenly over a band of heights; this one lets the landscape's material lie against the
// model as loose ground does: a pile of uneven height at the foot, thin drifts on flat tops
// close to the ground, and dirt that thins out up steep faces. Where the two surfaces meet,
// the higher one of the two shows (their fine heights compete), so the border is narrow and
// follows cracks and stones. Everything is placed by the world, never by a model's texture
// coordinates: two models that touch carry one pattern.
//
// Lengths are game units (about 70 to the metre), directions game space (x east, y north,
// z up). Plain functions of their arguments, no bindings.
import nvf_assets::terrain_macro::tm_noise2d_deriv;

// Heights above the ground over which anything is drawn at all, at the default band of 8.
const CONTACT_REACH: f32 = 40.0;
// The foot itself is always covered this high, whatever the two surfaces' heights say.
const CONTACT_RIM: f32 = 1.5;
// The pile's height at its lowest place, and at its highest against a steep face and anywhere
// else. Slopes and flat tops share it: a step between them would draw a road's lip as a line.
const CONTACT_PILE_LOW: f32 = 1.0;
const CONTACT_PILE_STEEP: f32 = 17.0;
const CONTACT_PILE_HIGH: f32 = 21.0;
// How far the model's own relief (0 to 1) and the ground's move the border, in units.
const CONTACT_RELIEF_MODEL: f32 = 6.0;
const CONTACT_RELIEF_GROUND: f32 = 4.0;
// Half the border's width close up, and at most (`contact_soft`).
const CONTACT_SOFT: f32 = 0.7;
const CONTACT_SOFT_LIMIT: f32 = 4.0;
// Drifts: the noise above which one lies, near the ground and at its highest, the heights
// between which that rises, the thickness a full step of noise makes and the most of it.
const CONTACT_DRIFT_LOW: f32 = 0.6;
const CONTACT_DRIFT_HIGH: f32 = 1.1;
const CONTACT_DRIFT_FROM: f32 = 6.0;
const CONTACT_DRIFT_TO: f32 = 32.0;
const CONTACT_DRIFT_STEP: f32 = 16.0;
const CONTACT_DRIFT_MOST: f32 = 3.0;
// How much lower pile and drifts lie on the flat tops of models that people keep clean.
const CONTACT_SWEPT: f32 = 6.0;
// Dirt on steep faces: its height at its lowest and highest places, and its share there
// where it begins.
const CONTACT_DIRT_LOW: f32 = 10.0;
const CONTACT_DIRT_HIGH: f32 = 40.0;
const CONTACT_DIRT_SHARE: f32 = 0.8;
// A share too small to be worth the landscape's reads.
const CONTACT_LEAST: f32 = 0.01;

// What lies at one place: the pile's and the drift's surface over the model's (negative:
// below it), the dirt's share, how flat the model is there (1 flat, 0 steep), and the pile's
// height over the ground.
struct ContactLevels {
    pile: f32,
    drift: f32,
    dirt: f32,
    level: f32,
    height: f32,
}

// The model's face at a fragment: its geometric normal and the change of the height across
// one pixel in the view's x and y.
struct ContactFace {
    normal: vec3<f32>,
    rise: vec2<f32>,
}

fn contact_none() -> ContactLevels {
    return ContactLevels(-1000.0, -1000.0, 0.0, 0.0, 0.0);
}

// The noise, spread out over 0 to 1 (a sum of value noises keeps close to its middle).
fn contact_spread(v: f32) -> f32 {
    return smoothstep(0.22, 0.78, v);
}

// `above` the height over the ground, `up` the z of the model's smooth normal, `controls`
// the band (8: as written here), the drifts' and the dirt's strength (0 to 1), and 1 for a
// model that people keep clean (a floor, a pavement): its flat tops hold about a third.
fn contact_levels(place: vec2<f32>, above: f32, up: f32, controls: vec4<f32>) -> ContactLevels {
    let scale = controls.x * 0.125;
    if above >= CONTACT_REACH * scale { return contact_none(); }
    let fine = tm_noise2d_deriv(place * (1.0 / 12.0) + vec2<f32>(3.7, 8.1)).x;
    let bank = contact_spread(0.5 * tm_noise2d_deriv(place * (1.0 / 150.0)).x
        + 0.32 * tm_noise2d_deriv(place * (1.0 / 41.0) + vec2<f32>(-5.3, 11.9)).x + 0.18 * fine);
    let level = smoothstep(0.80, 0.94, up);
    let highest = mix(CONTACT_PILE_STEEP, CONTACT_PILE_HIGH, smoothstep(0.35, 0.80, up));
    let height = scale * mix(CONTACT_PILE_LOW, highest, bank * bank);
    let swept = scale * CONTACT_SWEPT * controls.w * level;
    var drift = -1000.0;
    if controls.y > 0.0 && level > 0.0 {
        // Half of the drifts' noise is the pile's: they lie where the pile is high.
        let sand = contact_spread(0.5 * tm_noise2d_deriv(place * (1.0 / 260.0) + vec2<f32>(21.3, -4.9)).x
            + 0.32 * tm_noise2d_deriv(place * (1.0 / 62.0) + vec2<f32>(-13.1, 6.7)).x + 0.18 * fine);
        let least = mix(CONTACT_DRIFT_LOW, CONTACT_DRIFT_HIGH, smoothstep(CONTACT_DRIFT_FROM, CONTACT_DRIFT_TO, above / scale));
        drift = min(CONTACT_DRIFT_STEP * (0.5 * (sand + bank) - least - (1.0 - min(controls.y, 1.0)) - (1.0 - level)), CONTACT_DRIFT_MOST) - swept;
    }
    let thin = 1.0 - clamp(above / (scale * mix(CONTACT_DIRT_LOW, CONTACT_DIRT_HIGH, bank)), 0.0, 1.0);
    let dirt = CONTACT_DIRT_SHARE * clamp(controls.z, 0.0, 1.0) * (1.0 - smoothstep(0.35, 0.75, up)) * thin * thin;
    return ContactLevels(height - swept - above, drift, dirt, level, height);
}

// Half the border's width: `rise` is how much the height over the ground changes across a
// pixel, `pixel` how much ground the pixel covers. The two surfaces' heights are read as
// their pictures are, so their own filter keeps them calm; the pixel's length on the ground
// counts little, or a road seen at a flat angle would get a wide soft border again.
fn contact_soft(rise: f32, pixel: f32) -> f32 {
    return min(CONTACT_SOFT + rise + 0.25 * pixel, CONTACT_SOFT_LIMIT);
}

// Whether any pair of surface heights lets the landscape show here (1) or none (0): asked
// before the landscape's textures are read.
fn contact_reach(l: ContactLevels, above: f32, soft: f32) -> f32 {
    let most = max(max(l.pile, l.drift) + 0.5 * (CONTACT_RELIEF_MODEL + CONTACT_RELIEF_GROUND), CONTACT_RIM - above);
    return select(0.0, 1.0, most > -soft || l.dirt > CONTACT_LEAST);
}

// The landscape's share: `model` and `ground` the two surfaces' own heights (0 to 1).
fn contact_share(l: ContactLevels, above: f32, model: f32, ground: f32, soft: f32) -> f32 {
    let relief = CONTACT_RELIEF_MODEL * (0.5 - model) + CONTACT_RELIEF_GROUND * (ground - 0.5);
    let fill = max(max(l.pile, l.drift) + relief, CONTACT_RIM - above);
    let dirt = l.dirt * clamp(1.3 - model, 0.0, 1.0);
    return max(smoothstep(-soft, soft, fill), select(0.0, dirt, l.dirt > CONTACT_LEAST));
}

// How much of the landscape's normal its share brings along: all of it on flat tops; up a
// steep face it turns into the model's own over the pile's height, a fillet at the foot.
fn contact_normal_share(l: ContactLevels, above: f32) -> f32 {
    let fillet = 1.0 - smoothstep(0.25, 1.0, above / max(l.height, 1.0));
    return mix(fillet, 1.0, l.level);
}

// Where the landscape is read for a point `above` the ground on a face with `normal`: the
// ground's pattern goes on up the face at its own size, as if the ground were bent along
// it. A top-down projection would draw one row of texels down a steep face.
fn contact_place(place: vec2<f32>, normal: vec3<f32>, above: f32) -> vec2<f32> {
    return place - normal.xy * (clamp(above, 0.0, 4.0 * CONTACT_REACH) / (1.0 + max(normal.z, 0.0)));
}

// The change of `contact_place` across a pixel in which the place moves by `move_` and the
// height by `rise`.
fn contact_step(move_: vec2<f32>, normal: vec3<f32>, rise: f32) -> vec2<f32> {
    return move_ - normal.xy * (rise / (1.0 + max(normal.z, 0.0)));
}

fn contact_luminance(colour: vec3<f32>) -> f32 {
    return dot(colour, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// A surface's height (0 to 1) from its colour where nothing better is known: dark is deep.
// `middle` is the luminance that stands for 0.5; without one (0) every height is 0.5.
fn contact_height(colour: vec3<f32>, middle: f32) -> f32 {
    if middle < 0.0001 { return 0.5; }
    return clamp(0.5 + 0.3 * log2(max(contact_luminance(colour), 0.0001) / middle), 0.0, 1.0);
}
