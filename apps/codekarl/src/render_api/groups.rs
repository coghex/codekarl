//! Hit-region and scene-group host call implementations on `Shared`.

use ck_lua::ConfigValue;
use ck_render_2d::{PointRect, SceneWriter};
use ck_resources::AdmitError;

use crate::window_api::number;

use super::{Shared, arity, group_argument, group_from, number_argument};

impl Shared {
    pub(super) fn set_hit(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_hit";
        if !(2..=3).contains(&arguments.len()) {
            return Err(format!("{F}: expected (key, rects | nil, group?)"));
        }
        let Some(Some(ConfigValue::String(key))) = arguments.first() else {
            return Err(format!("{F}: `key` must be a string"));
        };
        let rects = match arguments.get(1).and_then(Option::as_ref) {
            None => None,
            Some(ConfigValue::Array(items)) => {
                let mut rects = Vec::with_capacity(items.len());
                for (index, item) in items.iter().enumerate() {
                    let ConfigValue::Table(table) = item else {
                        return Err(format!("{F}: rect {} must be a table", index + 1));
                    };
                    for field in table.keys() {
                        if !["x", "y", "width", "height"].contains(&field.as_str()) {
                            return Err(format!(
                                "{F}: rect {} has unknown field `{field}`",
                                index + 1
                            ));
                        }
                    }
                    let value = |name: &str| -> Result<f64, String> {
                        table.get(name).and_then(number).ok_or_else(|| {
                            format!("{F}: rect {} `{name}` must be a number", index + 1)
                        })
                    };
                    let (x, y, width, height) =
                        (value("x")?, value("y")?, value("width")?, value("height")?);
                    if width <= 0.0 || height <= 0.0 {
                        return Err(format!(
                            "{F}: rect {} width and height must be positive",
                            index + 1
                        ));
                    }
                    rects.push(PointRect::new(x, y, width, height));
                }
                Some(rects)
            }
            Some(_) => return Err(format!("{F}: `rects` must be an array or nil")),
        };
        let group = match arguments.get(2) {
            None | Some(None) => None,
            Some(Some(ConfigValue::String(text))) => Some(group_from(F, text)?),
            Some(Some(_)) => return Err(format!("{F}: `group` must be a group token string")),
        };
        if !ck_render_2d::valid_key(key) {
            return Err(format!("{F}: key must match [a-z0-9_]{{1,48}}"));
        }
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        self.check_service_open(F)?;
        writer
            .set_hit(key, rects, group)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    /// `render.set_hit_tag(key, tag | nil)`: gives the hit key `key` (set with `render.set_hit`) a tag, an opaque label of
    /// 1 to 128 printable ASCII characters, published with the key's regions, or takes it away with `nil`. The pointer router copies the tag of the region
    /// it hit-tested a button event against into the event (`tag`), so the UI can tell which drawing of a key the event was aimed at.
    pub(super) fn set_hit_tag(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_hit_tag";
        if arguments.len() != 2 {
            return Err(format!("{F}: expected (key, tag | nil)"));
        }
        let Some(Some(ConfigValue::String(key))) = arguments.first() else {
            return Err(format!("{F}: `key` must be a string"));
        };
        let tag = match arguments.get(1) {
            Some(None) => None,
            Some(Some(ConfigValue::String(tag))) => Some(tag.as_str()),
            _ => return Err(format!("{F}: `tag` must be a string or nil")),
        };
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{F}: {}", AdmitError::Ended));
        };
        self.check_service_open(F)?;
        writer
            .set_hit_tag(key, tag)
            .map_err(|error| format!("{F}: {error}"))?;
        self.note_accepted();
        Ok(Vec::new())
    }

    /// Runs one group edit on the writer, after the cheap argument checks and the ended check, and counts it as accepted.
    fn edit_groups(
        &self,
        function: &str,
        edit: impl FnOnce(&mut SceneWriter) -> Result<(), String>,
    ) -> Result<Vec<ConfigValue>, String> {
        let mut writer = self.writer();
        let Some(writer) = writer.as_mut() else {
            return Err(format!("{function}: {}", AdmitError::Ended));
        };
        self.check_service_open(function)?;
        edit(writer)?;
        self.note_accepted();
        Ok(Vec::new())
    }

    pub(super) fn create_group(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.create_group";
        arity(F, arguments, 0, "()")?;
        let mut token = None;
        self.edit_groups(F, |writer| {
            token = Some(
                writer
                    .create_group()
                    .map_err(|error| format!("{F}: {error}"))?,
            );
            Ok(())
        })?;
        let group = token.expect("the edit ran");
        Ok(vec![ConfigValue::String(group.token().to_string())])
    }

    pub(super) fn raise_group(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.raise_group";
        arity(F, arguments, 1, "(group)")?;
        let group = group_argument(F, arguments, 0)?;
        self.edit_groups(F, |writer| {
            writer
                .raise_group(group)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn lower_group(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.lower_group";
        arity(F, arguments, 1, "(group)")?;
        let group = group_argument(F, arguments, 0)?;
        self.edit_groups(F, |writer| {
            writer
                .lower_group(group)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn raise_groups(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.raise_groups";
        // One table of group tokens: an array, or the empty table (which the writer refuses as an empty list).
        let list: &[ConfigValue] = match arguments {
            [Some(ConfigValue::Array(items))] => items,
            [Some(ConfigValue::Table(table))] if table.is_empty() => &[],
            _ => {
                return Err(format!(
                    "{F}: expected one table of group tokens {{g1, ..., gn}}"
                ));
            }
        };
        let mut groups = Vec::with_capacity(list.len());
        for (index, item) in list.iter().enumerate() {
            let ConfigValue::String(text) = item else {
                return Err(format!(
                    "{F}: entry {} must be a group token string",
                    index + 1
                ));
            };
            groups.push(group_from(F, text)?);
        }
        self.edit_groups(F, |writer| {
            writer
                .raise_groups(&groups)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn set_group_visible(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_group_visible";
        arity(F, arguments, 2, "(group, visible)")?;
        let group = group_argument(F, arguments, 0)?;
        let Some(Some(ConfigValue::Bool(visible))) = arguments.get(1) else {
            return Err(format!("{F}: `visible` must be a boolean"));
        };
        let visible = *visible;
        self.edit_groups(F, |writer| {
            writer
                .set_group_visible(group, visible)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn set_group_offset(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_group_offset";
        arity(F, arguments, 3, "(group, x, y)")?;
        let group = group_argument(F, arguments, 0)?;
        let (x, y) = (
            number_argument(F, arguments, 1, "x")?,
            number_argument(F, arguments, 2, "y")?,
        );
        self.edit_groups(F, |writer| {
            writer
                .set_group_offset(group, x, y)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn set_group_clip(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.set_group_clip";
        arity(F, arguments, 2, "(group, {x, y, width, height} | nil)")?;
        let group = group_argument(F, arguments, 0)?;
        let clip = match arguments.get(1).and_then(Option::as_ref) {
            None => None,
            Some(ConfigValue::Table(table)) => {
                if let Some(unknown) = table
                    .keys()
                    .find(|key| !["x", "y", "width", "height"].contains(&key.as_str()))
                {
                    return Err(format!("{F}: unknown field `{unknown}`"));
                }
                let value = |name: &str| -> Result<f64, String> {
                    table
                        .get(name)
                        .and_then(number)
                        .ok_or_else(|| format!("{F}: `{name}` must be a number"))
                };
                Some(PointRect::new(
                    value("x")?,
                    value("y")?,
                    value("width")?,
                    value("height")?,
                ))
            }
            Some(_) => return Err(format!("{F}: the clip must be a table or nil")),
        };
        self.edit_groups(F, |writer| {
            writer
                .set_group_clip(group, clip)
                .map_err(|error| format!("{F}: {error}"))
        })
    }

    pub(super) fn destroy_group(
        &self,
        arguments: &[Option<ConfigValue>],
    ) -> Result<Vec<ConfigValue>, String> {
        const F: &str = "render.destroy_group";
        arity(F, arguments, 1, "(group)")?;
        let group = group_argument(F, arguments, 0)?;
        self.edit_groups(F, |writer| {
            writer
                .destroy_group(group)
                .map_err(|error| format!("{F}: {error}"))
        })
    }
}
