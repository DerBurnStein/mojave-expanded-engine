//! More than one bounce ([design]): the kernel with the volume of the round before fed back at every lit hit, as
//! nvf-rtgi's [`nvf_rtgi::fed_gathered`] has it. One round is one more bounce.
//!
//! It is a shader of its own, made of kernel.wgsl's text and fed.wgsl's: a kernel that is not fed is made of the same
//! text as ever, so nothing it computes can change. Off unless the engine is asked for further bounces.

use crate::live::WGSL;
use nvf_rtgi::V3;

const FED: &str = include_str!("fed.wgsl");

/// What is put into kernel.wgsl's `gather`: each text of the left stands there once, the right one in its place.
const CALLS: [(&str, &str); 4] = [
    ("        var under = vec3<f32>(0.0);\n", "        var under = vec3<f32>(0.0);\n        var around = vec3<f32>(0.0);\n"),
    // Beside the lamps of a lit surface: none of an unlit one or of a hidden side.
    ("            let these = near(spot);\n", "            let these = near(spot);\n            around = last_light(spot, g, n);\n"),
    ("        if unlit || any(total_light != vec3<f32>(0.0)) {\n", "        if unlit || any(total_light != vec3<f32>(0.0)) || any(around != vec3<f32>(0.0)) {\n"),
    // After the display sum's clip.
    ("        seen.light = light;\n", "        light += sent_on(a, around);\n        seen.light = light;\n"),
];

/// The fed kernel's text. An error where kernel.wgsl is not what [`CALLS`] was made for.
pub(crate) fn source() -> Result<String, String> {
    let mut out = WGSL.replace("\r\n", "\n");
    for (from, to) in CALLS {
        let found = out.matches(from).count();
        if found != 1 {
            return Err(format!("kernel.wgsl has {found} times, not once: {}", from.trim()));
        }
        out = out.replace(from, to);
    }
    out.push('\n');
    out.push_str(&FED.replace("\r\n", "\n"));
    Ok(out)
}

/// Bytes of the shader's `Last`.
pub(crate) const LAST: usize = 32;

/// Where the points of a volume are, for the kernel that reads it: a [`nvf_rtgi::SolvedVolume`]'s own numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The first point that is not of the shell.
    pub origin: V3,
    pub spacing: f32,
    /// Of the points, without the shell.
    pub dimensions: [u32; 3],
    /// Off a surface along its geometric normal, before it is read ([`nvf_rtgi::SolvedVolume::offset`]).
    pub offset: f32,
}

impl Placed {
    /// Of a volume as it was solved.
    pub fn of(v: &nvf_rtgi::SolvedVolume) -> Placed {
        Placed { origin: V3(v.origin), spacing: v.spacing, dimensions: v.dimensions, offset: v.offset }
    }

    /// Of a texture of this size, or why not.
    pub(crate) fn words(&self, size: [u32; 3]) -> Result<[u32; LAST / 4], String> {
        let [x, y, z] = self.dimensions.map(|d| u64::from(d) + 2);
        if self.dimensions.contains(&0) || size.map(u64::from) != [x, y, nvf_rtgi::SLABS as u64 * z] {
            return Err(format!("a texture of {size:?} for a volume of {:?} points", self.dimensions));
        }
        let fine = self.origin.0.iter().chain([&self.offset]).all(|v| v.is_finite()) && self.spacing.is_finite() && self.spacing > 0.0 && (1.0 / self.spacing).is_finite();
        if !fine {
            return Err(format!("{self:?}"));
        }
        let [a, b, c] = self.origin.0.map(f32::to_bits);
        let [u, v, w] = self.dimensions;
        Ok([a, b, c, (1.0 / self.spacing).to_bits(), u, v, w, self.offset.to_bits()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both texts parse, validate and become SPIR-V; the fed one alone has the two bindings, and its constants are the
    /// solver's.
    #[test]
    fn the_fed_kernel_parses_validates_and_becomes_spirv() {
        let source = source().unwrap();
        let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::RAY_QUERY);
        let info = validator.validate(&module).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        let options = naga::back::spv::Options { lang_version: (1, 4), ..Default::default() };
        assert!(!naga::back::spv::write_vec(&module, &info, &options, None).unwrap().is_empty());
        let at = |module: &naga::Module, binding| module.global_variables.iter().any(|(_, v)| v.binding == Some(naga::ResourceBinding { group: 0, binding }));
        assert!(at(&module, 10) && at(&module, 11));
        let plain = naga::front::wgsl::parse_str(WGSL).unwrap();
        assert!(!at(&plain, 10) && !at(&plain, 11), "a kernel that is not fed knows nothing of it");
        let (_, last) = module.types.iter().find(|(_, t)| t.name.as_deref() == Some("Last")).unwrap();
        let naga::TypeInner::Struct { members, span } = &last.inner else { panic!() };
        assert_eq!((*span as usize, members.iter().map(|m| m.offset).collect::<Vec<_>>()), (LAST, vec![0, 12, 16, 28]));
        for line in [format!("const MOST_SENT_ON: f32 = {:?};", nvf_rtgi::MOST_SENT_ON), format!("const LAST_THIN: f32 = {:?};", nvf_rtgi::THIN)] {
            assert!(source.contains(&line), "{line}");
        }
        assert_eq!(nvf_rtgi::SLABS, 4, "fed.wgsl reads four slabs");
    }

    /// Only `gather` is changed: without the calls and what stands behind it, it is the kernel's own text.
    #[test]
    fn the_rest_is_the_kernels_own_text() {
        let mut text = source().unwrap();
        text.truncate(text.len() - FED.replace("\r\n", "\n").len() - 1);
        for (from, to) in CALLS {
            text = text.replace(to, from);
        }
        assert_eq!(text, WGSL.replace("\r\n", "\n"));
    }

    #[test]
    fn what_a_volume_says_of_its_place() {
        let p = Placed { origin: V3::new(-64.0, 0.0, 128.0), spacing: 64.0, dimensions: [3, 4, 5], offset: 24.0 };
        let words = p.words([5, 6, 28]).unwrap();
        assert_eq!(words[4..7], [3, 4, 5]);
        assert_eq!([words[0], words[2], words[3], words[7]].map(f32::from_bits), [-64.0, 128.0, 1.0 / 64.0, 24.0]);
        assert!(p.words([5, 6, 27]).is_err() && p.words([5, 6, 7]).is_err());
        for wrong in [Placed { spacing: 0.0, ..p }, Placed { spacing: f32::NAN, ..p }, Placed { offset: f32::INFINITY, ..p }] {
            assert!(wrong.words([5, 6, 28]).is_err(), "{wrong:?}");
        }
        assert!(Placed { dimensions: [0, 4, 5], ..p }.words([2, 6, 28]).is_err());
    }
}
