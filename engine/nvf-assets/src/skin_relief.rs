//! The fine relief of skin: furrows, pores and creases, and a colour as uneven as skin's, made by
//! rule in the shader (skin_relief.wesl), in place of nif_material.wesl's value noise, which tilts the normal by
//! about a hundredth of a degree (nvf-shader-tests `skin_relief.rs`) [design]. Off unless
//! `NVF_SKIN_RELIEF=1`; under Subsurface scattering alone, whose skin branch it is part of.

use bevy::asset::{uuid_handle, Handle};
use bevy::log::info;
use bevy::reflect::Reflect;
use bevy::shader::Shader;
use std::sync::OnceLock;

/// Embedded handle for `skin_relief.wesl` (`nvf_assets::skin_relief`).
pub const RELIEF_SHADER: Handle<Shader> = uuid_handle!("5b1f0c64-2a7e-4f0d-9d6b-7e30c1a9d207");

/// The shader def of a skin shape's main pass that has it.
pub const SKIN_RELIEF_DEF: &str = "NVF_SKIN_RELIEF";

/// The environment variable that switches it on ([`enabled`]).
pub const SKIN_RELIEF_ENV: &str = "NVF_SKIN_RELIEF";

/// Whether this run has it (`NVF_SKIN_RELIEF=1`, read once at the start; off by default until its
/// look is settled).
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(SKIN_RELIEF_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("skin relief: furrows, pores and creases on skin ({SKIN_RELIEF_ENV}=1; seen with Subsurface scattering on)");
        }
        on
    })
}

/// The shader def of a skin shape's main pass whose diffuse light keeps the folds of its normal
/// map (nif_material.wesl `skin_fold_level`; nvforever sss.wesl `nvf_skin_fold_normal`).
pub const SKIN_FOLDS_DEF: &str = "NVF_SKIN_FOLDS";

/// The environment variable that switches the folds on ([`folds`]).
pub const SKIN_FOLDS_ENV: &str = "NVF_SKIN_FOLDS";

/// Whether this run's skin keeps its folds (`NVF_SKIN_FOLDS=1`, read once at the start; off by
/// default until its look is settled). Its own switch, with the fine relief or without.
pub fn folds() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(SKIN_FOLDS_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("skin folds: the light under the skin smooths its pores, not its folds ({SKIN_FOLDS_ENV}=1; seen with Subsurface scattering on)");
        }
        on
    })
}

/// The shader def of a skin shape's main pass that lets light through its thin parts by the
/// thickness measured in the mesh (nvforever sss.wesl `nvf_skin_through`).
pub const SKIN_THROUGH_DEF: &str = "NVF_SKIN_THROUGH";

/// The environment variable that switches it on ([`through`]).
pub const SKIN_THROUGH_ENV: &str = "NVF_SKIN_THROUGH";

/// Whether this run's skin has it (`NVF_SKIN_THROUGH=1`, read once at the start; off by default
/// until its look is settled). The meshes carry the thickness then ([`crate::skin_curvature::bake`]).
pub fn through() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(SKIN_THROUGH_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("skin: light comes through its thin parts by their measured thickness ({SKIN_THROUGH_ENV}=1; seen with Subsurface scattering on)");
        }
        on
    })
}

/// The shader def of a skin shape's main pass that draws a weak normal map stronger
/// (nif_material.wesl `SKIN_WOMEN_GAIN`).
pub const SKIN_WOMEN_DEF: &str = "NVF_SKIN_WOMEN";

/// The environment variable that switches it on ([`women`]).
pub const SKIN_WOMEN_ENV: &str = "NVF_SKIN_WOMEN";

/// Whether this run's women have it (`NVF_SKIN_WOMEN=1`, read once at the start; off by default
/// until its look is settled).
pub fn women() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var(SKIN_WOMEN_ENV).is_ok_and(|v| v.trim() == "1");
        if on {
            info!("skin: women's faces and bodies have as much relief as men's ({SKIN_WOMEN_ENV}=1; seen with Subsurface scattering on)");
        }
        on
    })
}

/// The normal maps that hold about half the relief of the men's between 1 and 6 mm [observed: the
/// mean tilt of each size, of the masters' fourteen maps of heads, bodies and hands]. An old
/// woman's (`oldfemale`) and a woman's hand are as strong as the men's.
const WEAK_MAPS: [&str; 5] =
    ["female\\headhuman_n.dds", "female\\headhumanold_n.dds", "female\\upperbodyfemale_n.dds", "raiderfemale\\headhuman_n.dds", "raiderfemale\\upperbodyfemale_n.dds"];

/// Whether `normal` (a texture path, `textures\` or not) names one of the game's weak skin maps.
/// Whether the game's file is the one behind the name is the caller's to ask
/// (`TextureSource::games_own`): a mod's own map is left as its maker made it.
pub fn weak_map(normal: &str) -> bool {
    let path = normal.replace('/', "\\").to_ascii_lowercase();
    let path = path.strip_prefix("textures\\").unwrap_or(&path);
    path.strip_prefix("characters\\").is_some_and(|p| WEAK_MAPS.contains(&p))
}

/// The kind of skin a shape shows, which decides what the relief has where; its number is what
/// the shader reads (`NifSurfaceUniform::terrain`, z on a skin shape).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reflect)]
pub enum SkinKind {
    /// No skin, or skin with a relief of its own: a ghoul's is ragged in its pictures, a
    /// child's smooth.
    #[default]
    None = 0,
    Face = 1,
    OldFace = 2,
    Hand = 3,
    Body = 4,
}

/// The kind of a shape of the skin shader (`skin`) by the file it takes its colour from, as the
/// game names them (`…\characters\<kind>\headhuman.dds`, `headhumanold.dds`, `handmale.dds`,
/// `upperbodymale.dds`; docs/spec-notes/actors.md §3.1); a body's without a file.
pub fn skin_kind(skin: bool, diffuse: Option<&str>) -> SkinKind {
    if !skin {
        return SkinKind::None;
    }
    let Some(diffuse) = diffuse else { return SkinKind::Body };
    let path = diffuse.replace('/', "\\").to_ascii_lowercase();
    let mut folders = path.rsplit('\\');
    let (file, folder) = (folders.next().unwrap_or_default(), folders.next().unwrap_or_default());
    if ["ghoul", "child"].iter().any(|k| folder.contains(k) || file.contains(k)) {
        SkinKind::None
    } else if file.starts_with("head") {
        if folder.starts_with("old") || file.contains("old") { SkinKind::OldFace } else { SkinKind::Face }
    } else if file.starts_with("hand") {
        SkinKind::Hand
    } else if file.starts_with("upperbody") {
        SkinKind::Body
    } else {
        SkinKind::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weak_maps_are_the_womens_faces_and_bodies() {
        for weak in [r"textures\characters\female\headhuman_n.dds", "Characters/RaiderFemale/HeadHuman_N.DDS", r"characters\female\upperbodyfemale_n.dds", r"characters\female\headhumanold_n.dds"] {
            assert!(weak_map(weak), "{weak}");
        }
        for own in [r"characters\male\headhuman_n.dds", r"characters\oldfemale\headhuman_n.dds", r"characters\female\handfemale_n.dds", r"characters\female\headhuman.dds", r"characters\ghoulfemale\headhuman_n.dds", r"mod\characters\female\headhuman_n.dds", ""] {
            assert!(!weak_map(own), "{own}");
        }
    }

    #[test]
    fn the_kind_of_skin_goes_by_the_file_its_colour_comes_from() {
        let kind = |f: &str| skin_kind(true, Some(f));
        assert_eq!(kind(r"textures\characters\male\headhuman.dds"), SkinKind::Face);
        assert_eq!(kind("Characters/RaiderFemale/HeadHuman.DDS"), SkinKind::Face);
        for old in [r"characters\male\headhumanold.dds", r"characters\old\headhuman.dds", r"textures\characters\oldfemale\headhuman.dds"] {
            assert_eq!(kind(old), SkinKind::OldFace, "{old}");
        }
        assert_eq!(kind(r"characters\male\handmale.dds"), SkinKind::Hand);
        assert_eq!(kind(r"characters\male\handmale_1st.dds"), SkinKind::Hand);
        assert_eq!(kind(r"characters\female\upperbodyfemale.dds"), SkinKind::Body);
        for own in [r"characters\ghoul\headhuman.dds", r"characters\ghoulfemale\handfemale.dds", r"characters\child\headhuman.dds", r"characters\childfemale\upperbodyfemale.dds", r"armor\made\glove.dds"] {
            assert_eq!(kind(own), SkinKind::None, "{own}");
        }
        assert_eq!(skin_kind(true, None), SkinKind::Body);
        assert_eq!(skin_kind(false, Some(r"characters\male\headhuman.dds")), SkinKind::None);
        assert_eq!([SkinKind::None, SkinKind::Face, SkinKind::OldFace, SkinKind::Hand, SkinKind::Body].map(|k| k as u8), [0, 1, 2, 3, 4], "the shader's numbers");
    }
}
