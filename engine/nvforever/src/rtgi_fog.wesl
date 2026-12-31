// NVForever: a room's fog in the light of the room's volume [design, #3009; docs/design/rtgi-volume.md
// "Under Physical lighting"], imported by the patched pbr_functions.wesl `nvf_fog_at` under Physical
// lighting. It reads the volume that rtgi_volume.wesl declares and the light there does not call it.

import nvforever::rtgi_volume::{nvf_rtgi, nvf_rtgi_texture, nvf_rtgi_sampler, nvf_rtgi_luminance};

// How many times as bright as the cell's fog of `colour` is where the luminance of the light around
// is `around` [design; the twin with its tests is nvf-rtgi fog.rs `fog_times`]: as bright as that
// light where it is less than the fog's own, never darker than the cell's where it is more, brighter
// once it is above the colour's largest channel; between `sky.z` and `sky.y`.
fn nvf_rtgi_fog_times(colour: vec3<f32>, around: f32) -> f32 {
    let own = nvf_rtgi_luminance(colour);
    if !(own > 0.0) {
        return 1.0;
    }
    let peak = max(max(colour.r, colour.g), colour.b);
    return clamp(max(around / peak, min(around / own, 1.0)), nvf_rtgi.sky.z, nvf_rtgi.sky.y);
}

// The colour of a room's fog under Physical lighting for what is seen at `p` from `eye` [design; the
// twin with its tests is nvf-rtgi fog.rs `lit_fog`], where a room's `sky.y` asks for it: `colour` the cell's,
// kept as a tint, its brightness by the light around between `near` and `far` along the way. A
// room's fog grows evenly with the distance between the two, so every piece of the way counts alike.
// The light around is the volume's mean light (C0, the first slab), display-linear as the fog's
// colour is, with the surfaces' gain; each place is one read of an explicit level. A place where no
// point counts has no say, and where none has the colour is the cell's. The same for the same line
// in every frame: nothing random, nothing kept. The exterior window has no part in it.
fn nvf_rtgi_fog(colour: vec3<f32>, near: f32, far: f32, eye: vec3<f32>, p: vec3<f32>) -> vec3<f32> {
    if nvf_rtgi.sky.x > 0.5 || !(nvf_rtgi.sky.y > 0.0) {
        return colour;
    }
    let way = p - eye;
    let length_of_it = length(way);
    let start = max(near, 0.0);
    let end = min(length_of_it, far);
    if !(end > start) {
        return colour;
    }
    // How many places are read, evenly apart (nvf-rtgi fog.rs `FOG_PLACES`).
    let places = 6;
    var light = 0.0;
    var counted = 0.0;
    for (var i = 0; i < places; i++) {
        let at = start + (end - start) * (f32(i) + 0.5) / f32(places);
        let q = (eye + way * (at / length_of_it) - nvf_rtgi.origin.xyz) * nvf_rtgi.origin.w;
        if all(q > vec3(-1.0)) && all(q < nvf_rtgi.dimensions.xyz) {
            let c0 = textureSampleLevel(nvf_rtgi_texture, nvf_rtgi_sampler, (q + 1.5) * nvf_rtgi.atlas.xyz, 0.0);
            light += nvf_rtgi_luminance(max(c0.rgb, vec3(0.0))) / max(c0.a, nvf_rtgi.fit.z);
            counted += min(c0.a / nvf_rtgi.fit.z, 1.0);
        }
    }
    if !(counted > 0.0) {
        return colour;
    }
    let times = nvf_rtgi_fog_times(colour, nvf_rtgi.physical.y * light / counted);
    return colour * mix(1.0, times, min(counted, 1.0) * clamp(nvf_rtgi.light.z, 0.0, 1.0));
}
