//! Legacy and scene-API quad host call implementations on `Shared`.

use std::sync::Arc;
#[cfg(test)]
use std::sync::PoisonError;

use ck_lua::ConfigValue;
use ck_render_2d::{Quad, Tint, validate_rect};
use ck_resources::{AdmitError, TextureKey};

use super::{
    FIELDS, QUAD_FIELDS, Shared, arity, field, group_from, legacy_message, number_argument,
    parse_tint, quad_argument,
};

impl Shared {
    pub(super) fn quad(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        let [Some(ConfigValue::Table(table))] = arguments else {
            return Err("render.quad: expected one table {image=, x=, y=, width=, height=}".into());
        };
        if let Some(unknown) = table.keys().find(|key| !FIELDS.contains(&key.as_str())) {
            return Err(format!("render.quad: unknown field `{unknown}`"));
        }
        let name = match table.get("image") {
            Some(ConfigValue::String(name)) => name,
            Some(_) => return Err("render.quad: `image` must be a string".into()),
            None => return Err("render.quad: `image` is missing".into()),
        };
        let (x, y) = (
            field("render.quad", table, "x")?.unwrap_or(0.0),
            field("render.quad", table, "y")?.unwrap_or(0.0),
        );
        let (width, height) = (
            field("render.quad", table, "width")?,
            field("render.quad", table, "height")?,
        );
        if self.upgraded {
            return self.quad_through_the_lane(name, x, y, width, height);
        }
        let Some(assets) = &self.assets else {
            return Err(
                "render.quad: there is no assets directory: run with --config, so that the `[render]` table's `assets` has a directory to be relative to"
                    .into(),
            );
        };
        let image = assets
            .open(name)
            .map_err(|error| format!("render.quad: {error}"))?;
        let quad = Quad::new(Arc::new(image), x, y, width, height)
            .map_err(|error| format!("render.quad: {name}: {error}"))?;
        #[cfg(test)]
        if let Some(hold) = &self.after_decode {
            hold();
        }
        // Everything was checked: now, and only now, the scene changes.
        let writer = self.writer();
        let Some(writer) = writer.as_ref() else {
            return Err("render: run has ended".into());
        };
        writer.set_quad(quad);
        self.note_accepted();
        Ok(Vec::new())
    }

    /// `render.quad` on the upgraded backend: the lane reads and decodes the image and admits the texture **without the
    /// writer's lock** (that is synchronous I/O), and the lock is taken only for the O(1) looks and to install.
    fn quad_through_the_lane(
        &self,
        name: &str,
        x: f64,
        y: f64,
        width: Option<f64>,
        height: Option<f64>,
    ) -> Result<Vec<ConfigValue>, String> {
        let Some(lane) = &self.lane else {
            return Err("render.quad: there is no resource service in this run".into());
        };
        let ended = match self.writer().as_ref() {
            Some(writer) => writer.is_ended(),
            None => return Err("render: run has ended".into()),
        };
        #[cfg(test)]
        self.seam("before_admit");
        let admission = lane
            .admit(ended, name, x, y, width, height)
            .map_err(|error| legacy_message(&error, name))?;
        #[cfg(test)]
        self.seam("after_admit");
        // A writer that ended while the image decoded drops the admission, which releases its texture.
        let writer = self.writer();
        let Some(writer) = writer.as_ref() else {
            return Err("render: run has ended".into());
        };
        lane.install(writer, admission)
            .map_err(|error| legacy_message(&error, name))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    #[cfg(test)]
    fn seam(&self, point: &'static str) {
        let seam = self
            .lane_seam
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(seam) = seam {
            seam(point);
        }
    }

    pub(super) fn clear_quad(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        if !arguments.is_empty() {
            return Err("render.clear_quad takes no arguments".into());
        }
        let writer = self.writer();
        let Some(writer) = writer.as_ref() else {
            return Err("render: run has ended".into());
        };
        match (&self.lane, self.upgraded) {
            (Some(lane), true) => lane.clear(writer),
            _ => writer.clear_quad(),
        }
        self.note_accepted();
        Ok(Vec::new())
    }

    pub(super) fn create_quad(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        let [Some(ConfigValue::Table(table))] = arguments else {
            return Err(
                "render.create_quad: expected one table {texture=, x=, y=, width=, height=}".into(),
            );
        };
        if let Some(unknown) = table
            .keys()
            .find(|key| !QUAD_FIELDS.contains(&key.as_str()))
        {
            return Err(format!("render.create_quad: unknown field `{unknown}`"));
        }
        let texture = match table.get("texture") {
            Some(ConfigValue::String(text)) => text,
            Some(_) => {
                return Err("render.create_quad: `texture` must be a texture token string".into());
            }
            None => return Err("render.create_quad: `texture` is missing".into()),
        };
        let key = TextureKey::from_token(texture)
            .map_err(|error| format!("render.create_quad: {error}"))?;
        let group = match table.get("group") {
            None => None,
            Some(ConfigValue::String(text)) => Some(group_from("render.create_quad", text)?),
            Some(_) => {
                return Err("render.create_quad: `group` must be a group token string".into());
            }
        };
        let x = field("render.create_quad", table, "x")?.unwrap_or(0.0);
        let y = field("render.create_quad", table, "y")?.unwrap_or(0.0);
        let width = field("render.create_quad", table, "width")?
            .ok_or("render.create_quad: `width` is missing")?;
        let height = field("render.create_quad", table, "height")?
            .ok_or("render.create_quad: `height` is missing")?;
        let tint = match table.get("tint") {
            None => Tint::WHITE,
            Some(ConfigValue::String(value)) => parse_tint("render.create_quad", "tint", value)?,
            Some(_) => return Err("render.create_quad: `tint` must be #rrggbb or #rrggbbaa".into()),
        };
        // Every cheap check comes before the backend/ended refusal and before any reference is taken.
        validate_rect(x, y, width, height)
            .map_err(|error| format!("render.create_quad: {error}"))?;
        let service = self.scene_service("render.create_quad")?;
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("render.create_quad: {}", AdmitError::Ended));
        };
        // The reference is taken only now, after every check, and is dropped again by the writer's own refusal (geometry,
        // a full scene): nothing stays retained by a call that fails.
        let reference = service
            .retain(key)
            .map_err(|error| format!("render.create_quad: {error}"))?;
        let quad = writer
            .create_quad_in(group, reference, x, y, width, height)
            .map_err(|error| format!("render.create_quad: {error}"))?;
        if tint != Tint::WHITE {
            writer
                .set_tint(quad, tint)
                .map_err(|error| format!("render.create_quad: {error}"))?;
        }
        self.note_accepted();
        Ok(vec![ConfigValue::String(quad.token().to_string())])
    }

    pub(super) fn set_position(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_position";
        arity(F, arguments, 3, "(quad, x, y)")?;
        let quad = quad_argument(F, arguments)?;
        let (x, y) = (
            number_argument(F, arguments, 1, "x")?,
            number_argument(F, arguments, 2, "y")?,
        );
        // The writer's own rule for a position (a one-point rectangle), before the backend/ended refusal.
        validate_rect(x, y, 1.0, 1.0).map_err(|error| format!("{F}: {error}"))?;
        self.scene_service(F)?;
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        writer
            .set_position(quad, x, y)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    pub(super) fn set_tint(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_tint";
        arity(F, arguments, 2, "(quad, color)")?;
        let quad = quad_argument(F, arguments)?;
        let Some(ConfigValue::String(value)) = arguments.get(1).and_then(Option::as_ref) else {
            return Err(format!("{F}: `color` must be #rrggbb or #rrggbbaa"));
        };
        let tint = parse_tint(F, "color", value)?;
        self.scene_service(F)?;
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        writer
            .set_tint(quad, tint)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    pub(super) fn set_rect(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_rect";
        arity(F, arguments, 5, "(quad, x, y, width, height)")?;
        let quad = quad_argument(F, arguments)?;
        let (x, y, width, height) = (
            number_argument(F, arguments, 1, "x")?,
            number_argument(F, arguments, 2, "y")?,
            number_argument(F, arguments, 3, "width")?,
            number_argument(F, arguments, 4, "height")?,
        );
        validate_rect(x, y, width, height).map_err(|error| format!("{F}: {error}"))?;
        self.scene_service(F)?;
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        writer
            .set_rect(quad, x, y, width, height)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    pub(super) fn destroy_quad(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.destroy_quad";
        arity(F, arguments, 1, "(quad)")?;
        let quad = quad_argument(F, arguments)?;
        self.scene_service(F)?;
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        writer
            .destroy_quad(quad)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }
}
