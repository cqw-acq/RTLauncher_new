use fastnbt::{from_bytes, to_bytes, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use super::level_dat::decompress_level_dat;

/// 修改 NBT 文件中的参数值
/// 参数：
///   - world_folder_abs_path: 世界文件夹的绝对路径
///   - param_name: 要修改的参数名
///   - new_value: 要修改成的值（支持 String, i64, bool 类型）
/// 返回：Result<(), String> 表示操作是否成功
pub fn modify_nbt_param(
    world_folder_abs_path: &str,
    param_name: &str,
    new_value: NBTValue,
) -> Result<(), String> {
    use flate2::read::GzDecoder;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::{Read, Write};

    let path = Path::new(world_folder_abs_path);
    let level_dat_path = path.join("level.dat");

    // 读取并解压文件
    let bytes = fs::read(&level_dat_path).map_err(|e| format!("读取文件失败: {}", e))?;

    let mut decoder = GzDecoder::new(&bytes[..]);
    let mut decompressed = Vec::new();
    decoder
        .read_to_end(&mut decompressed)
        .map_err(|_| "解压文件失败".to_string())?;

    // 解析 NBT 数据
    let mut nbt_value: Value =
        from_bytes(&decompressed).map_err(|e| format!("解析 NBT 数据失败: {:?}", e))?;

    // 递归查找并修改参数
    modify_value_recursive(&mut nbt_value, param_name, &new_value)?;

    // 序列化、压缩并写入文件
    let modified_bytes = to_bytes(&nbt_value).map_err(|e| format!("序列化失败: {:?}", e))?;

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&modified_bytes)
        .map_err(|_| "压缩失败".to_string())?;

    let compressed = encoder
        .finish()
        .map_err(|e| format!("完成压缩失败: {}", e))?;

    fs::write(&level_dat_path, compressed).map_err(|e| format!("写入文件失败: {}", e))?;

    Ok(())
}

/// 修改 NBT 文件中的参数值（字符串版本）
/// 参数：
///   - world_folder_abs_path: 世界文件夹的绝对路径
///   - param_name: 要修改的参数名，仅支持：keepInventory、mobGriefing、doFireTick、allowCommands
///   - new_value: 要修改成的值（字符串类型，会自动转换为适当的NBT类型）
/// 返回：Result<(), String> 表示操作是否成功
pub fn modify_nbt_param_str(
    world_folder_abs_path: &str,
    param_name: &str,
    new_value: &str,
) -> Result<(), String> {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    // 验证参数名是否合法（支持驼峰命名和下划线命名）
    let param_name_lower = param_name.to_lowercase().replace("_", "");
    if !matches!(
        param_name_lower.as_str(),
        "keepinventory" | "mobgriefing" | "dofiretick" | "allowcommands"
    ) {
        return Err(format!(
            "不支持的参数名: {}，仅支持: keepInventory, mobGriefing, doFireTick, allowCommands",
            param_name
        ));
    }

    let path = Path::new(world_folder_abs_path);
    let level_dat_path = path.join("level.dat");

    // 读取文件
    let bytes = fs::read(&level_dat_path).map_err(|e| format!("读取文件失败: {}", e))?;

    // 使用改进的解压函数（支持两种格式）
    let decompressed = decompress_level_dat(&bytes).map_err(|_| "解压文件失败".to_string())?;

    // 解析 NBT 数据
    let mut root: Value =
        from_bytes(&decompressed).map_err(|e| format!("解析 NBT 数据失败: {:?}", e))?;

    // 转换字符串值为适当的 NBT 类型
    // 注意：游戏规则(GameRules)中的布尔值存储为 String("true"/"false")
    //       allowCommands 存储为 Byte(0/1)
    let is_game_rule = matches!(
        param_name_lower.as_str(),
        "keepinventory" | "mobgriefing" | "dofiretick"
    );
    
    let value_to_set = if let Ok(b) = new_value.parse::<bool>() {
        if is_game_rule {
            // 游戏规则的布尔值存储为 NBT String
            Value::String(if b {
                "true".to_string()
            } else {
                "false".to_string()
            })
        } else {
            // allowCommands 等字段的布尔值存储为 NBT Byte
            Value::Byte(if b { 1 } else { 0 })
        }
    } else if let Ok(i) = new_value.parse::<i64>() {
        if i >= i8::MIN as i64 && i <= i8::MAX as i64 {
            Value::Byte(i as i8)
        } else if i >= i16::MIN as i64 && i <= i16::MAX as i64 {
            Value::Short(i as i16)
        } else if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
            Value::Int(i as i32)
        } else {
            Value::Long(i)
        }
    } else if let Ok(f) = new_value.parse::<f64>() {
        Value::Double(f)
    } else {
        Value::String(new_value.to_string())
    };

    // 根据参数名修改对应的值
    if let Value::Compound(root_map) = &mut root {
        // 获取 Data 节点
        if let Some(Value::Compound(data_map)) = root_map.get_mut("Data") {
            // 处理游戏规则（keepInventory、mobGriefing、doFireTick）
            if matches!(
                param_name_lower.as_str(),
                "keepinventory" | "mobgriefing" | "dofiretick"
            ) {
                // 若 GameRules 不存在则自动创建
                if !data_map.contains_key("GameRules") {
                    data_map.insert("GameRules".to_string(), Value::Compound(HashMap::new()));
                }
                if let Some(Value::Compound(game_rules)) = data_map.get_mut("GameRules") {
                    // 优先查找已有的同名键（大小写和下划线可能不同），否则直接用标准名写入
                    let existing_key = game_rules
                        .keys()
                        .find(|k| k.to_lowercase().replace("_", "") == param_name_lower)
                        .cloned();
                    let key = existing_key.unwrap_or_else(|| param_name.to_string());
                    game_rules.insert(key, value_to_set);
                } else {
                    return Err("GameRules 节点类型不是 Compound".to_string());
                }
            }
            // 处理 allowCommands
            else if param_name_lower == "allowcommands" {
                // 查找已有键（大小写和下划线不敏感），若不存在则直接创建
                let existing_key = data_map
                    .keys()
                    .find(|k| k.to_lowercase().replace("_", "") == param_name_lower)
                    .cloned();
                let key = existing_key.unwrap_or_else(|| "allowCommands".to_string());
                data_map.insert(key, value_to_set);
            }
        } else {
            return Err("Data 节点不存在".to_string());
        }
    } else {
        return Err("NBT 数据格式错误".to_string());
    }

    // 序列化、压缩并写入文件
    let modified_bytes = to_bytes(&root).map_err(|e| format!("序列化失败: {:?}", e))?;

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&modified_bytes)
        .map_err(|_| "压缩失败".to_string())?;

    let compressed = encoder
        .finish()
        .map_err(|e| format!("完成压缩失败: {}", e))?;

    fs::write(&level_dat_path, compressed).map_err(|e| format!("写入文件失败: {}", e))?;

    Ok(())
}

/// 递归查找并修改 NBT 值
fn modify_value_recursive(
    value: &mut Value,
    param_name: &str,
    new_value: &NBTValue,
) -> Result<(), String> {
    match value {
        Value::Compound(map) => {
            // 检查当前 Compound 是否包含目标参数
            if map.contains_key(param_name) {
                map.insert(param_name.to_string(), new_value.to_value());
                return Ok(());
            }
            // 递归查找子 Compound
            for (_, v) in map.iter_mut() {
                if let Err(e) = modify_value_recursive(v, param_name, new_value) {
                    if e != "参数未找到" {
                        return Err(e);
                    }
                } else {
                    return Ok(());
                }
            }
            Err("参数未找到".to_string())
        }
        Value::List(list) => {
            // 递归查找 List 中的元素
            for v in list.iter_mut() {
                if let Err(e) = modify_value_recursive(v, param_name, new_value) {
                    if e != "参数未找到" {
                        return Err(e);
                    }
                } else {
                    return Ok(());
                }
            }
            Err("参数未找到".to_string())
        }
        _ => Err("参数未找到".to_string()),
    }
}

/// NBT 值的枚举类型
#[derive(Debug, Clone)]
pub enum NBTValue {
    String(String),
    Int(i32),
    Long(i64),
    Short(i16),
    Byte(i8),
    Float(f32),
    Double(f64),
    Bool(bool),
}

impl NBTValue {
    fn to_value(&self) -> Value {
        match self {
            NBTValue::String(s) => Value::String(s.clone()),
            NBTValue::Int(i) => Value::Int(*i),
            NBTValue::Long(l) => Value::Long(*l),
            NBTValue::Short(s) => Value::Short(*s),
            NBTValue::Byte(b) => Value::Byte(*b),
            NBTValue::Float(f) => Value::Float(*f),
            NBTValue::Double(d) => Value::Double(*d),
            NBTValue::Bool(b) => Value::Byte(if *b { 1 } else { 0 }),
        }
    }
}
