use fastnbt::Value;
use serde::Deserialize;
use std::collections::HashMap;

mod instances;
mod level_dat;
mod nbt_edit;
mod resource_pack;

pub use level_dat::parse_level_dat;
pub use nbt_edit::modify_nbt_param_str;
pub use resource_pack::find_resource_packs;

/// 从 Value 中提取布尔值
/// Minecraft 的布尔值可能以多种形式存储：
/// - Byte: 1 或 0
/// - String: "true" 或 "false"（游戏规则常用）
fn parse_bool_value(value: &Value) -> bool {
    match value {
        Value::Byte(b) => *b != 0,
        Value::Short(s) => *s != 0,
        Value::Int(i) => *i != 0,
        Value::Long(l) => *l != 0,
        Value::String(s) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

/// 从 Value 中提取字符串值
fn parse_string_value(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Byte(b) => Some(b.to_string()),
        Value::Short(s) => Some(s.to_string()),
        Value::Int(i) => Some(i.to_string()),
        Value::Long(l) => Some(l.to_string()),
        Value::Float(f) => Some(f.to_string()),
        Value::Double(d) => Some(d.to_string()),
        _ => None,
    }
}

/// 从 Value 中提取 i64 值（用于种子）
fn parse_long_value(value: &Value) -> Option<i64> {
    match value {
        Value::Long(l) => Some(*l),
        Value::Int(i) => Some(*i as i64),
        Value::Short(s) => Some(*s as i64),
        Value::Byte(b) => Some(*b as i64),
        Value::String(s) => s.parse::<i64>().ok(),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
pub struct LevelInfo {
    #[serde(default)]
    #[serde(rename = "RandomSeed")]
    pub random_seed: Option<i64>,
    
    #[serde(default)]
    #[serde(rename = "Seed")]
    pub seed: Option<i64>,
    
    #[serde(default)]
    #[serde(rename = "GameRules")]
    pub game_rules: Option<Value>,
    
    #[serde(default)]
    #[serde(rename = "WorldGenSettings")]
    pub world_gen_settings: Option<Value>,
    
    #[serde(default)]
    #[serde(rename = "allowCommands")]
    pub allow_commands: Option<Value>,
    
    // 1.18+ 的游戏规则可能存储在 Data 级别
    #[serde(default)]
    #[serde(rename = "keepInventory")]
    pub keep_inventory: Option<Value>,
    
    #[serde(default)]
    #[serde(rename = "mobGriefing")]
    pub mob_griefing: Option<Value>,
    
    #[serde(default)]
    #[serde(rename = "doFireTick")]
    pub do_fire_tick: Option<Value>,
}

impl Default for LevelInfo {
    fn default() -> Self {
        Self {
            random_seed: None,
            seed: None,
            game_rules: Some(Value::Compound(HashMap::new())),
            world_gen_settings: None,
            allow_commands: None,
            keep_inventory: None,
            mob_griefing: None,
            do_fire_tick: None,
        }
    }
}

#[derive(Debug, Deserialize)]
struct RootCompound {
    #[serde(rename = "Data")]
    data: LevelInfo,
}
