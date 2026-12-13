use fastnbt::{from_bytes, Value};
use std::fs;
use std::path::Path;

use super::parse_bool_value;

/// 尝试解压 level.dat 文件内容
/// 支持两种格式：直接GZIP或带长度前缀的GZIP
pub(super) fn decompress_level_dat(bytes: &[u8]) -> Result<Vec<u8>, ()> {
    use flate2::read::GzDecoder;
    use std::io::Read;

    // 先尝试直接解压（格式1）
    let mut decoder = GzDecoder::new(bytes);
    let mut decompressed = Vec::new();
    if decoder.read_to_end(&mut decompressed).is_ok() {
        // 验证是否是有效的NBT数据（应该以TAG_Compound的ID 10开头）
        if !decompressed.is_empty() && decompressed[0] == 10 {
            return Ok(decompressed);
        }
    }

    // 如果直接解压失败或数据无效，尝试格式2：跳过前4字节（小端序长度）
    if bytes.len() > 4 {
        let mut decoder = GzDecoder::new(&bytes[4..]);
        let mut decompressed = Vec::new();
        if decoder.read_to_end(&mut decompressed).is_ok() {
            if !decompressed.is_empty() && decompressed[0] == 10 {
                return Ok(decompressed);
            }
        }
    }

    Err(())
}

/// 解析level.dat文件，返回种子和游戏规则信息
/// 参数：world_folder_abs_path - 世界文件夹的绝对路径
/// 返回：Option<Vec<String>> - 包含RandomSeed或seed的值，keepInventory的值，mobGriefing的值，doFireTick的值，allowCommands的值的数组
pub fn parse_level_dat(world_folder_abs_path: &str) -> Option<Vec<String>> {
    let path = Path::new(world_folder_abs_path);
    let level_dat_path = path.join("level.dat");

    // 检查level.dat文件是否存在
    if !level_dat_path.exists() || !level_dat_path.is_file() {
        eprintln!("level.dat 文件不存在: {:?}", level_dat_path);
        return None;
    }

    // 读取文件内容
    let bytes = match fs::read(&level_dat_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("读取 level.dat 失败: {:?}", e);
            return None;
        }
    };

    // 使用改进的解压函数
    let decompressed = match decompress_level_dat(&bytes) {
        Ok(d) => d,
        Err(_) => {
            eprintln!("解压 level.dat 失败");
            return None;
        }
    };
    
    // 直接解析为 Value（动态类型）
    let root: Value = match from_bytes(&decompressed) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("解析 NBT 数据失败: {:?}", e);
            return None;
        }
    };
    
    // 使用 match 块一次性提取所有需要的数据
    let result = match root {
        Value::Compound(root_map) => {
            match root_map.get("Data") {
                Some(Value::Compound(data_compound)) => {
                    // ============ 获取种子值 ============
                    let seed_value = 
                        // 尝试 RandomSeed（传统位置）
                        data_compound.get("RandomSeed").and_then(|v| match v {
                            Value::Long(l) => Some(*l),
                            _ => None,
                        })
                        // 尝试 Seed
                        .or_else(|| data_compound.get("Seed").and_then(|v| match v {
                            Value::Long(l) => Some(*l),
                            _ => None,
                        }))
                        // 尝试 WorldGenSettings.seed（某些版本）
                        .or_else(|| {
                            if let Some(Value::Compound(settings)) = data_compound.get("WorldGenSettings") {
                                settings.get("seed").and_then(|v| match v {
                                    Value::Long(l) => Some(*l),
                                    Value::Int(i) => Some(*i as i64),
                                    _ => None,
                                })
                            } else {
                                None
                            }
                        })
                        // 尝试 WorldGenSettings.dimensions.minecraft:the_nether.generator.seed（1.18+ 版本）
                        .or_else(|| {
                            if let Some(Value::Compound(settings)) = data_compound.get("WorldGenSettings") {
                                if let Some(Value::Compound(dimensions)) = settings.get("dimensions") {
                                    if let Some(Value::Compound(nether)) = dimensions.get("minecraft:the_nether") {
                                        if let Some(Value::Compound(generator)) = nether.get("generator") {
                                            generator.get("seed").and_then(|v| match v {
                                                Value::Long(l) => Some(*l),
                                                Value::Int(i) => Some(*i as i64),
                                                _ => None,
                                            })
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        })
                        // 尝试 WorldGenSettings.dimensions.minecraft:overworld.generator.seed（备用）
                        .or_else(|| {
                            if let Some(Value::Compound(settings)) = data_compound.get("WorldGenSettings") {
                                if let Some(Value::Compound(dimensions)) = settings.get("dimensions") {
                                    if let Some(Value::Compound(overworld)) = dimensions.get("minecraft:overworld") {
                                        if let Some(Value::Compound(generator)) = overworld.get("generator") {
                                            generator.get("seed").and_then(|v| match v {
                                                Value::Long(l) => Some(*l),
                                                Value::Int(i) => Some(*i as i64),
                                                _ => None,
                                            })
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    }
                                } else {
                                    None
                                }
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);

                    // ============ 获取 allowCommands ============
                    let allow_commands = data_compound
                        .get("allowCommands")
                        .map(|v| parse_bool_value(v))
                        .unwrap_or(false);

                    // ============ 获取游戏规则 ============
                    match data_compound.get("GameRules") {
                        Some(Value::Compound(game_rules)) => {
                            let keep_inventory = game_rules
                                .get("keepInventory")
                                .map(|v| parse_bool_value(v))
                                .unwrap_or(false);
                            let mob_griefing = game_rules
                                .get("mobGriefing")
                                .map(|v| parse_bool_value(v))
                                .unwrap_or(false);
                            let do_fire_tick = game_rules
                                .get("doFireTick")
                                .map(|v| parse_bool_value(v))
                                .unwrap_or(false);
                            
                            Some(vec![
                                seed_value.to_string(),
                                keep_inventory.to_string(),
                                mob_griefing.to_string(),
                                do_fire_tick.to_string(),
                                allow_commands.to_string(),
                            ])
                        }
                        _ => {
                            eprintln!("未找到 GameRules 节点");
                            Some(vec![
                                seed_value.to_string(),
                                "false".to_string(),
                                "false".to_string(),
                                "false".to_string(),
                                allow_commands.to_string(),
                            ])
                        }
                    }
                }
                _ => {
                    eprintln!("Data 节点不是 Compound 类型");
                    None
                }
            }
        }
        _ => {
            eprintln!("NBT 根节点不是 Compound 类型");
            None
        }
    };
    
    result
}
