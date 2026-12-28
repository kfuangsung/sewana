//! The icons the UI needs: the component library's own, plus a few more from the same set.

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString, assets::Assets as ComponentAssets};

gpui_kit::assets::icon_assets!(MoreIcons, [Columns2, FileText, GitBranch, Image, Paperclip, Palette, Pencil]);

/// Give this to `application().with_assets(…)`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match MoreIcons.load(path) {
            Ok(Some(bytes)) => Ok(Some(bytes)),
            _ => ComponentAssets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = ComponentAssets.list(path)?;
        paths.extend(MoreIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}
