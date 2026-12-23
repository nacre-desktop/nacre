use crate::{
    context::{array, hash, yes, Context},
    model, text, Result,
};
use serde_json::{json, Value};

impl Context {
    pub fn localized(&self, input: &Value) -> Value {
        match input {
            Value::Array(rows) => json!(rows.iter().map(|v| self.localized(v)).collect::<Vec<_>>()),
            Value::Object(values) => {
                let mut result = input.clone();
                for key in ["name", "label", "description", "confirm"] {
                    if let Some(id) = values.get(&format!("{key}Id")).and_then(Value::as_str) {
                        result[key] = json!(self.tr(
                            id,
                            values.get(key).and_then(Value::as_str).unwrap_or(""),
                            json!({})
                        ));
                    }
                }
                result
            }
            _ => input.clone(),
        }
    }
    pub fn emoji_row(&self, entry: &Value) -> Value {
        let mut aliases = vec![entry["value"].clone()];
        aliases.extend(array(&entry["aliases"]).iter().cloned());
        let mut row = self.value_row(
            "actions.emoji",
            &hash(&text::field(entry, "value")),
            &text::field(entry, "name"),
            "copy",
            entry["value"].clone(),
            "mood",
            entry["category"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| {
                    self.tr(
                        "launcher.provider.copy-this-emoji",
                        "Copy this emoji",
                        json!({}),
                    )
                })
                .as_str(),
            json!({"emoji":entry["value"],"aliases":aliases}),
        );
        row["searchIndex"] = model::search_index(&row);
        row
    }
    pub(crate) fn emoji_search_matches(&self, query: &str) -> &[Value] {
        if !query.is_empty() && self.previews["emojiQuery"] == query {
            array(&self.previews["emojiMatches"])
        } else {
            &[]
        }
    }
    pub fn provider(&self, route: &str, query: &str) -> Result<Vec<Value>> {
        let Some(node) = self.rows().iter().find(|node| node["id"] == route) else {
            return Ok(Vec::new());
        };
        let kind = node["provider"].as_str().unwrap_or("");
        let tr = |id, fallback| self.tr(id, fallback, json!({}));
        Ok(match kind{
            ""=>Vec::new(),"apps"=>self.apps(),
            "windows"=>array(&self.compositor["windows"]).iter().map(|client|{let title=client["title"].as_str().filter(|s|!s.is_empty()).unwrap_or_else(||client["wmClass"].as_str().unwrap_or(""));self.value_row(route,&text::literal(&client["windowId"]),title,"focus",client["windowId"].clone(),"window",&self.tr("launcher.provider.workspace","Workspace {workspace}",json!({"workspace":client["workspace"]["name"]})),json!({}))}).collect(),
            "clipboard"=>array(&self.extras["clips"]).iter().map(|entry|{let title=entry["title"].as_str().filter(|s|!s.is_empty()).map(str::to_owned).unwrap_or_else(||tr("launcher.provider.clipboard-item","Clipboard item"));self.value_row(route,&text::literal(&entry["id"]),&title,"copy-clip",entry["id"].clone(),"content_paste",&tr("launcher.provider.copied-item","Copied item"),json!({"preview":if yes(&entry["image"]){text::field(entry,"thumbnail")}else{String::new()},"previewText":if yes(&entry["image"]){String::new()}else{text::field(entry,"title")},"clipboard":true,"pinned":entry["pinned"]==true,"checked":entry["pinned"]==true,"status":if yes(&entry["pinned"]){tr("launcher.workflows.pinned","Pinned")}else{String::new()}}))}).collect(),
            "keys"=>array(&self.extras["keys"]).iter().enumerate().map(|(index,entry)|self.value_row(route,&format!("binding-{index}"),entry["description"].as_str().filter(|s|!s.is_empty()).unwrap_or_else(||entry["key"].as_str().unwrap_or("")),"info",json!("shortcut"),"keyboard",&text::field(entry,"key"),json!({"shortcut":entry["key"],"disabled":false}))).collect(),
            "emoji"=>{if !query.is_empty(){self.emoji_search_matches(query).iter().map(|e|self.emoji_row(e)).collect()}else{let mut rows:Vec<_>=self.emoji_entries.as_slice().iter().map(|e|self.emoji_row(&self.localized(e))).collect();let favorites=array(&self.preferences["favorites"]);let recent=array(&self.preferences["recent"]);rows.sort_by_key(|row|{let id=json!(model::stable(row));(!favorites.contains(&id),recent.iter().position(|v|*v==id).unwrap_or(999))});rows}},
            "timers"=>array(&self.snapshot["reminders"]).iter().map(|entry|{let unit=text::field(entry,"unit");let due=entry["due"].as_f64().unwrap_or(0.0) as i64;let time=if let Some(offset)=self.utc_offset_seconds{chrono::DateTime::from_timestamp(due+i64::from(offset),0).map(|v|v.format("%H:%M").to_string()).unwrap_or_default()}else{chrono::DateTime::from_timestamp(due,0).map(|v|v.with_timezone(&chrono::Local).format("%H:%M").to_string()).unwrap_or_default()};self.value_row(route,unit.get(..unit.len().saturating_sub(6)).unwrap_or(""),&text::field(entry,"label"),"timer-cancel",entry["unit"].clone(),"timer",&tr("launcher.provider.cancel-this-reminder","Cancel this reminder"),json!({"status":self.tr("ui.menu-context.status.until-value0","Until {value0}",json!({"value0":time}))}))}).collect(),
            "webapps"=>array(&self.snapshot["webapps"]).iter().map(|entry|self.value_row(route,&text::field(entry,"id"),&text::field(entry,"label"),"webapp",entry["id"].clone(),"public",&text::field(entry,"url"),json!({"webapp":true}))).collect(),
            "installed"=>array(&self.snapshot["packages"]).iter().filter(|e|query.is_empty()||model::normalized(&text::field(e,"name")).contains(&model::normalized(query))).take(100).map(|entry|self.value_row(route,&hash(&text::field(entry,"name")),&text::field(entry,"name"),"remove-package",entry["name"].clone(),"inventory_2",&text::field(entry,"version"),json!({"package":entry["name"],"status":tr("ui.menu-context.status.installed","Installed")}))).collect(),
            "packages"=>if self.package_query==model::scope(query)["text"].as_str().unwrap_or(""){self.packages.iter().map(|entry|{let installed=array(&self.snapshot["packages"]).iter().any(|p|p["name"]==entry["name"]);let mut extra=json!({"package":entry["name"],"checked":installed,"disabled":installed});if installed{extra["status"]=json!(tr("ui.menu-context.status.installed","Installed"));}else if let Some(v)=entry.get("repository"){extra["status"]=v.clone();}self.value_row(route,&hash(&text::field(entry,"name")),&text::field(entry,"name"),"install-package",entry["name"].clone(),"download",&text::field(entry,"description"),extra)}).collect()}else{Vec::new()},
            other=>return self.other_provider(other,route,query),
        })
    }
    pub fn other_provider(&self, kind: &str, route: &str, _query: &str) -> Result<Vec<Value>> {
        Ok(match kind {
            "fonts" => self.font_rows(route == "style.mono-fonts"),
            "software" => self.software_rows(route),
            "software-ai" => self
                .software_rows(route)
                .into_iter()
                .filter(|r| r["category"] == "ai")
                .collect(),
            "software-themes" => self.theme_rows(),
            "software-extensions" => self.extension_rows(),
            "environments" => self.environment_rows(),
            "system-speed" => self.system_rows("speed"),
            "system-hardware" => self.system_rows("hardware"),
            "system-setup" => self.system_rows("setup"),
            "health-fixits" => self.system_rows("health"),
            "tui-apps" => self.tui_rows(),
            // SH-1203-14: retired sources that user menus may still name.
            "wifi" | "bluetooth" | "audio" | "wallpapers" | "accents" => Vec::new(),
            _ => return Err(format!("Unknown provider {kind}").into()),
        })
    }
}
