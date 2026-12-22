use kit_ui::gpui::{AssetSource, SharedString};
use std::borrow::Cow;
pub struct Icons;
impl AssetSource for Icons {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let icon: &'static [u8] = match path {
            "lodestone" => include_bytes!("../assets/lodestone.svg"),
            "database" => include_bytes!("../assets/icons/database.svg"),
            "gear" => include_bytes!("../assets/icons/gear.svg"),
            "stop" => include_bytes!("../assets/icons/stop.svg"),
            "plus-large" => include_bytes!("../assets/icons/plus-large.svg"),
            "play" => include_bytes!("../assets/icons/play.svg"),
            "terminal" => include_bytes!("../assets/icons/terminal.svg"),
            "restart" => include_bytes!("../assets/icons/restart.svg"),
            "users" => include_bytes!("../assets/icons/users.svg"),
            "trash" => include_bytes!("../assets/icons/trash.svg"),
            "folderopen" => include_bytes!("../assets/icons/folderopen.svg"),
            "edit" => include_bytes!("../assets/icons/edit.svg"),
            "vanilla" => include_bytes!("../assets/icons/server.svg"),
            "paper" => include_bytes!("../assets/icons/paper.svg"),
            "purpur" => include_bytes!("../assets/icons/purpur.svg"),
            "fabric" => include_bytes!("../assets/icons/fabric.svg"),
            "forge" => include_bytes!("../assets/icons/forge.svg"),
            "quilt" => include_bytes!("../assets/icons/quilt.svg"),
            "folia" => include_bytes!("../assets/icons/folia.svg"),
            "bungeecord" => include_bytes!("../assets/icons/bungeecord.svg"),
            "waterfall" => include_bytes!("../assets/icons/waterfall.svg"),
            "velocity" => include_bytes!("../assets/icons/velocity.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(icon)))
    }
    fn list(&self, _: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec![])
    }
}
