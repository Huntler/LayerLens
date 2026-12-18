//! Header metadata: nozzle, filament diameter, colours, types and other slicer settings.

use std::collections::BTreeMap;

use crate::Options;

/// Metadata read from the file's header and config comments.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Header {
    /// Nozzle diameter in mm (from the file, else the default).
    pub nozzle_diameter: f32,
    /// Whether the nozzle diameter came from the file.
    pub nozzle_from_file: bool,
    /// Filament diameter in mm.
    pub filament_diameter: f32,
    /// Filament colours per tool (`filament_colour`, falling back to `extruder_colour`).
    pub filament_colours: Vec<Option<[u8; 3]>>,
    /// Filament types per tool ("PLA").
    pub filament_types: Vec<String>,
    /// Filament preset names per tool.
    pub filament_names: Vec<String>,
    /// The print plate type ("Textured PEI Plate"), when declared.
    pub bed_type: Option<String>,
    /// Nominal layer height in mm, when declared.
    pub layer_height: Option<f32>,
    /// Layer count announced in the header.
    pub layer_count: Option<u32>,
    /// Whether spiral vase mode is on.
    pub spiral_vase: bool,
    /// All `key = value` and header `key: value` pairs, first occurrence wins.
    pub pairs: BTreeMap<String, String>,
}

/// Parses "#RRGGBB" (also "#RRGGBBAA" and "RRGGBB").
pub fn parse_hex_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_matches('"').trim_start_matches('#');
    if s.len() != 6 && s.len() != 8 {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(s.get(i..i + 2)?, 16).ok();
    Some([p(0)?, p(2)?, p(4)?])
}

fn split_list(v: &str) -> Vec<String> {
    let sep = if v.contains(';') { ';' } else { ',' };
    v.split(sep).map(|s| s.trim().trim_matches('"').to_string()).collect()
}

fn first_num(v: &str) -> Option<f32> {
    split_list(v).first().and_then(|s| s.parse::<f32>().ok()).filter(|x| x.is_finite() && *x > 0.0)
}

impl Header {
    pub(crate) fn from_pairs(pairs: &[(String, String)], opts: &Options) -> Header {
        let mut map = BTreeMap::new();
        for (k, v) in pairs {
            map.entry(k.clone()).or_insert_with(|| v.clone());
        }
        let get = |keys: &[&str]| keys.iter().find_map(|k| map.get(*k)).cloned();
        let nozzle = get(&["nozzle_diameter", "EXTRUDER_TRAIN.0.NOZZLE.DIAMETER", "nozzle_diameters"]).and_then(|v| first_num(&v));
        let fil_d =
            opts.filament_diameter_override.or_else(|| get(&["filament_diameter", "EXTRUDER_TRAIN.0.MATERIAL.DIAMETER"]).and_then(|v| first_num(&v)));
        let colours: Vec<Option<[u8; 3]>> = get(&["filament_colour", "filament_color"])
            .map(|v| split_list(&v).iter().map(|c| parse_hex_color(c)).collect())
            .filter(|v: &Vec<Option<[u8; 3]>>| v.iter().any(|c| c.is_some()))
            .or_else(|| get(&["extruder_colour"]).map(|v| split_list(&v).iter().map(|c| parse_hex_color(c)).collect()))
            .unwrap_or_default();
        let types = get(&["filament_type"]).map(|v| split_list(&v)).unwrap_or_default();
        let names = get(&["filament_settings_id"]).map(|v| split_list(&v)).unwrap_or_default();
        let layer_count = get(&["total layer number", "total_layer_count", "LAYER_COUNT"]).and_then(|v| v.trim().parse::<u32>().ok());
        Header {
            nozzle_diameter: nozzle.unwrap_or(opts.default_nozzle),
            nozzle_from_file: nozzle.is_some(),
            filament_diameter: fil_d.unwrap_or(opts.default_filament_diameter),
            filament_colours: colours,
            filament_types: types,
            filament_names: names,
            bed_type: get(&["curr_bed_type"]).map(|s| s.trim().to_string()),
            layer_height: get(&["layer_height", "Layer height"]).and_then(|v| first_num(&v)),
            layer_count,
            spiral_vase: get(&["spiral_mode", "spiral_vase"]).is_some_and(|v| v.trim() == "1"),
            pairs: map,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(parse_hex_color("#FF9016"), Some([255, 144, 22]));
        assert_eq!(parse_hex_color("\"#00AE42FF\""), Some([0, 174, 66]));
        assert_eq!(parse_hex_color("nope"), None);
        let pairs = vec![("filament_colour".to_string(), "#FFFFFF;#FF9016".to_string()), ("nozzle_diameter".to_string(), "0.4,0.4".to_string())];
        let h = Header::from_pairs(&pairs, &Options::default());
        assert_eq!(h.filament_colours, vec![Some([255, 255, 255]), Some([255, 144, 22])]);
        assert!((h.nozzle_diameter - 0.4).abs() < 1e-6);
    }
}
