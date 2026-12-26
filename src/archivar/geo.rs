pub const MAGIC_BGR: [u8; 4] = *b"BGR1";
pub const MAGIC_NRS: [u8; 4] = *b"NRS1";
pub const MAGIC_SDARN: [u8; 4] = *b"SDN1";
pub const MAGIC_SDRAW: [u8; 4] = *b"SDN2";
pub const MAGIC_ARGO: [u8; 4] = *b"ARG1";
pub const MAGIC_FDSN: [u8; 4] = *b"FDS1";
pub const MAGIC_GIC: [u8; 4] = *b"GIC1";
pub const MAGIC_IMAGE: [u8; 4] = *b"IMG1";
pub const MAGIC_IGETS: [u8; 4] = *b"IGT1";
pub const MAGIC_GBCO: [u8; 4] = *b"GBCO";
pub const MAGIC_SLB2: [u8; 4] = *b"SLB2";
pub const MAGIC_OCS: [u8; 4] = *b"OCS1";
pub const MAGIC_GMR: [u8; 4] = *b"GMR1";
pub const MAGIC_EMOD: [u8; 4] = *b"EMOD";
pub const MAGIC_ISSLIS: [u8; 4] = *b"ISL1";
pub const MAGIC_LISOTD: [u8; 4] = *b"LOT1";
pub const MAGIC_TRMMLIS: [u8; 4] = *b"TRL1";
pub const MAGIC_GLML1B: [u8; 4] = *b"GLM1";
pub const MAGIC_GLML2: [u8; 4] = *b"GLM2";
pub const MAGIC_SMG: [u8; 4] = *b"SMG1";
pub const MAGIC_IAGA: [u8; 4] = *b"IGA1";
pub const MAGIC_GHCN: [u8; 4] = *b"GHC1";
pub const MAGIC_GSOD: [u8; 4] = *b"GSD1";
pub const MAGIC_ISD: [u8; 4] = *b"ISD1";
pub const MAGIC_CDM: [u8; 4] = *b"CDM1";
pub const MAGIC_DCDB: [u8; 4] = *b"DCD1";
pub const MAGIC_KEO: [u8; 4] = *b"KEO1";
pub const MAGIC_WOD: [u8; 4] = *b"WOD1";
pub const MAGIC_HINET: [u8; 4] = *b"HNT1";
pub const MAGIC_COSMIC: [u8; 4] = *b"CSM1";
pub const MAGIC_ONC: [u8; 4] = *b"ONC1";
pub const MAGIC_NXR: [u8; 4] = *b"NXR1";
pub const MAGIC_USCRN: [u8; 4] = *b"USC1";
pub const MAGIC_GDP: [u8; 4] = *b"GDPT";
pub const MAGIC_CHAMP: [u8; 4] = *b"CHP1";
pub const MAGIC_CHAMPM: [u8; 4] = *b"CHM1";
pub const MAGIC_OOI: [u8; 4] = *b"OOI1";
pub const MAGIC_LAS: [u8; 4] = *b"LAS1";
pub const MAGIC_KYOTO: [u8; 4] = *b"KYO1";
pub const MAGIC_HFR: [u8; 4] = *b"HFR1";
pub const MAGIC_OSM: [u8; 4] = *b"OSM1";
pub const MAGIC_TOAR: [u8; 4] = *b"TOA1";
pub const MAGIC_OGM: [u8; 4] = *b"OGM1";
pub const MAGIC_NOHR: [u8; 4] = *b"NOH1";
pub const MAGIC_DECAPS: [u8; 4] = crate::decaps::MAGIC;
pub const MAGIC_GOSAT: [u8; 4] = *b"G3L1";
pub const MAGIC_ESACCI_SST: [u8; 4] = *b"ESS1";
pub const MAGIC_ASCAT: [u8; 4] = *b"ASC1";
pub const MAGIC_CSES_LAP: [u8; 4] = *b"CSL1";
pub const MAGIC_CSES_EFD: [u8; 4] = *b"CSE1";
pub const MAGIC_CSES_HPM: [u8; 4] = *b"CSH1";
pub const MAGIC_CSES_SCM: [u8; 4] = *b"CSC1";
pub const MAGIC_CEIN: [u8; 4] = *b"CEI1";
pub const MAGIC_IERS_LOD: [u8; 4] = *b"IRD1";
pub const MAGIC_VNP46A3: [u8; 4] = *b"NTL1";
pub const MAGIC_GHSL: [u8; 4] = *b"GHS1";
pub const MAGIC_EPA_AQS: [u8; 4] = *b"EPA1";
pub const MAGIC_EPA_AQS_VOC: [u8; 4] = *b"EPV1";
pub const MAGIC_OSM_PBF: [u8; 4] = super::osm_pbf::MAGIC;
pub const MAGIC_EIONET_CDR: [u8; 4] = *b"ECD1";
pub const MAGIC_HADISST: [u8; 4] = *b"HIS1";
pub const MAGIC_EAGLEI: [u8; 4] = *b"EGL1";
pub const MAGIC_GOEV: [u8; 4] = *b"GOEV";
pub const MAGIC_KPVT_MAP: [u8; 4] = *b"KPM1";
pub const MAGIC_MWO_MAP: [u8; 4] = *b"MWM1";

const ERSST_J2000_UNIX_OFFSET: f64 = 946_728_000.0;
const ERSST_SECS_PER_DAY: f64 = 86_400.0;

fn ersst_iso_to_tdb(lsk: &crate::lsk::LeapSeconds, iso: &str) -> Option<f64> {
    let date = iso.get(0..10)?;
    let (y, rest) = date.split_once('-')?;
    let (m, d) = rest.split_once('-')?;
    let year: i64 = y.parse().ok()?;
    let month: i64 = m.parse().ok()?;
    let day: i64 = d.parse().ok()?;
    let days = crate::lsk::days_from_civil(year, month, day)?;
    let unix = days as f64 * ERSST_SECS_PER_DAY;
    let leap = lsk.leap_at(unix)?;
    Some(unix + lsk.delta_t_a + leap - ERSST_J2000_UNIX_OFFSET)
}

pub fn parse_ersstv5_csv(text: &str, lsk: &crate::lsk::LeapSeconds) -> Vec<GeoRec> {
    let mut records = Vec::new();
    for line in text.lines().skip(2) {
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 5 {
            continue;
        }
        let Some(t) = ersst_iso_to_tdb(lsk, cols[0].trim()) else {
            continue;
        };
        let Some(lat) = cols[2].trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(lon) = cols[3].trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(ssta) = cols[4].trim().parse::<f64>().ok().filter(|v| v.is_finite()) else {
            continue;
        };
        records.push(GeoRec {
            t,
            lat,
            lon,
            alt: 0.0,
            freq: 0.0,
            bin_width: 0.0,
            val: ssta,
            comp: COMP_ERSSTV5,
            station: 0,
        });
    }
    records
}

const OSM_PHENOMENON: &str = "Temperatur";
const OSM_UNIT: &str = "°C";
const OOI_STATION_LAT: f64 = 46.05;
const OOI_STATION_LON: f64 = -125.0;

fn osm_coords(obj: &crate::archivar::json::JsonVal) -> Option<(f64, f64)> {
    use crate::archivar::json::{JsonVal, jpath_val, scalar_of};
    if let (Some(lat_v), Some(lon_v)) = (jpath_val(obj, "lat"), jpath_val(obj, "lon")) {
        if let (Some(lat), Some(lon)) = (scalar_of(lat_v), scalar_of(lon_v)) {
            return Some((lat, lon));
        }
    }
    if let Some(JsonVal::Arr(a)) = jpath_val(obj, "coordinates") {
        if a.len() >= 2 {
            let lon = scalar_of(&a[0])?;
            let lat = scalar_of(&a[1])?;
            return Some((lat, lon));
        }
    }
    let lat = jpath_val(obj, "coordinates.latitude").and_then(scalar_of)?;
    let lon = jpath_val(obj, "coordinates.longitude").and_then(scalar_of)?;
    Some((lat, lon))
}

fn osm_detail_record(
    detail: &crate::archivar::json::JsonVal,
    lsk: &crate::archivar::LeapSeconds,
) -> Option<GeoRec> {
    use crate::archivar::json::{JsonVal, jpath_val, jstr, scalar_of};
    let coords = match jpath_val(detail, "currentLocation.coordinates") {
        Some(JsonVal::Arr(a)) if a.len() >= 2 => a,
        _ => return None,
    };
    let lon = scalar_of(&coords[0])?;
    let lat = scalar_of(&coords[1])?;
    if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let sensors = match jpath_val(detail, "sensors") {
        Some(JsonVal::Arr(a)) => a,
        _ => return None,
    };
    for sensor in sensors {
        if jstr(sensor, "title").as_deref() != Some(OSM_PHENOMENON) {
            continue;
        }
        if jstr(sensor, "unit").as_deref() != Some(OSM_UNIT) {
            continue;
        }
        let value = match jpath_val(sensor, "lastMeasurement.value") {
            Some(v) => scalar_of(v),
            None => continue,
        }?;
        if !value.is_finite() {
            continue;
        }
        let t = jstr(sensor, "lastMeasurement.createdAt")
            .and_then(|ts| crate::archivar::parse_iso_tdb(&ts, lsk))?;
        return Some(GeoRec {
            t,
            lat,
            lon,
            alt: 0.0,
            freq: 0.0,
            bin_width: 0.0,
            val: value,
            comp: COMP_OSM_TEMP,
            station: 0,
        });
    }
    None
}

fn osm_row_record(
    row: &crate::archivar::json::JsonVal,
    lsk: &crate::archivar::LeapSeconds,
) -> Option<GeoRec> {
    use crate::archivar::json::{jpath_val, jstr, scalar_of};
    if let Some(phenomenon) = jstr(row, "phenomenon") {
        if phenomenon != OSM_PHENOMENON {
            return None;
        }
    }
    if let Some(unit) = jstr(row, "unit") {
        if unit != OSM_UNIT {
            return None;
        }
    }
    let value = scalar_of(&jpath_val(row, "value")?.clone())?;
    if !value.is_finite() {
        return None;
    }
    let (lat, lon) = osm_coords(row)?;
    if !lat.is_finite() || !lon.is_finite() || !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
        return None;
    }
    let stamp = jstr(row, "createdAt").or_else(|| jstr(row, "timestamp"))?;
    let t = crate::archivar::parse_iso_tdb(&stamp, lsk)?;
    Some(GeoRec {
        t,
        lat,
        lon,
        alt: 0.0,
        freq: 0.0,
        bin_width: 0.0,
        val: value,
        comp: COMP_OSM_TEMP,
        station: 0,
    })
}

pub fn parse_opensensemap_text(
    text: &str,
    lsk: &crate::archivar::LeapSeconds,
) -> Option<Vec<GeoRec>> {
    use crate::archivar::json::{JsonVal, parse_json};
    let json = parse_json(text)?;
    let items = match json {
        JsonVal::Arr(a) => a,
        JsonVal::Obj(map) => vec![JsonVal::Obj(map)],
        _ => return None,
    };
    let mut records = Vec::new();
    for item in &items {
        if let Some(r) = osm_detail_record(item, lsk) {
            records.push(r);
            continue;
        }
        if let Some(r) = osm_row_record(item, lsk) {
            records.push(r);
        }
    }
    if records.is_empty() {
        return None;
    }
    records.sort_by(|a, b| {
        a.t.total_cmp(&b.t)
            .then(a.lat.total_cmp(&b.lat))
            .then(a.lon.total_cmp(&b.lon))
    });
    Some(records)
}

pub fn parse_opensensemap_json(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let lsk = crate::archivar::embedded_lsk()?;
    parse_opensensemap_text(text, &lsk)
}

fn ooi_parse_time(s: &str) -> Option<f64> {
    if s.len() < 19 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let mo: i64 = s.get(5..7)?.parse().ok()?;
    let d: i64 = s.get(8..10)?.parse().ok()?;
    let h: i64 = s.get(11..13)?.parse().ok()?;
    let mi: i64 = s.get(14..16)?.parse().ok()?;
    let se: i64 = s.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let days = crate::lsk::days_from_civil(y, mo, d)?;
    Some(days as f64 * 86400.0 + (h * 3600 + mi * 60 + se) as f64)
}

pub fn parse_ooi_pco2_csv(bytes: &[u8]) -> Option<Vec<GeoRec>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut header: Option<Vec<String>> = None;
    let mut out = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let cols: Vec<&str> = t.split(',').collect();
        if header.is_none() {
            header = Some(cols.iter().map(|c| c.trim().to_string()).collect());
            continue;
        }
        let names = header.as_ref()?;
        let Some(ti) = names.iter().position(|n| n == "time") else {
            continue;
        };
        let Some(time_s) = cols.get(ti).and_then(|v| ooi_parse_time(v.trim())) else {
            continue;
        };
        let Some(pi) = names
            .iter()
            .position(|n| n == "surface_partial_pressure_of_carbon_dioxide_in_sea_water")
        else {
            return None;
        };
        let Some(pco2) = cols.get(pi).and_then(|v| v.trim().parse::<f64>().ok()) else {
            continue;
        };
        if !pco2.is_finite() || pco2 <= 0.0 {
            continue;
        }
        let freq = crate::archivar::spectral::SPECTRAL_NO_BAND;
        out.push(GeoRec {
            t: time_s,
            lat: OOI_STATION_LAT,
            lon: OOI_STATION_LON,
            alt: 0.0,
            freq,
            bin_width: 3600.0,
            val: pco2,
            comp: 0,
            station: 0,
        });
        if let Some(si) = names.iter().position(|n| n == "sea_surface_temperature") {
            if let Some(sst) = cols.get(si).and_then(|v| v.trim().parse::<f64>().ok()) {
                if sst.is_finite() {
                    out.push(GeoRec {
                        t: time_s,
                        lat: OOI_STATION_LAT,
                        lon: OOI_STATION_LON,
                        alt: 0.0,
                        freq,
                        bin_width: 3600.0,
                        val: sst,
                        comp: 1,
                        station: 0,
                    });
                }
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub const REC_BYTES: usize = 60;
pub const GBCO_REC_BYTES: usize = 24;
pub const SMG_REC_BYTES: usize = 64;

pub const COMP_BGR_AZIM: u32 = 1;
pub const COMP_BGR_VAPP: u32 = 2;
pub const COMP_BGR_RMS: u32 = 3;
pub const COMP_BGR_FREQ: u32 = 4;
pub const COMP_BGR_MAX: u32 = 4;

pub const COMP_NRS_PSD: u32 = 1;

pub const COMP_SDARN_V: u32 = 1;
pub const COMP_SDARN_POWER: u32 = 2;

pub const COMP_FDSN_BHZ: u32 = 1;
pub const COMP_FDSN_BDF: u32 = 2;
pub const COMP_FDSN_MAX: u32 = 2;

pub const COMP_CEIN_BDF: u32 = 1;
pub const COMP_CEIN_MAX: u32 = 1;

pub const COMP_IERS_LOD: u32 = 1;
pub const COMP_IERS_LOD_MAX: u32 = 1;

pub const COMP_VNP46A3_NIGHTLIGHT: u32 = 1;
pub const COMP_VNP46A3_MAX: u32 = 1;

pub const COMP_GHSL_BUILT: u32 = 1;
pub const COMP_GHSL_MAX: u32 = 1;

pub const COMP_EPA_AQS_PM25: u32 = 1;
pub const COMP_EPA_AQS_MAX: u32 = 1;
pub const COMP_EPA_AQS_VOC_MAX: u32 = 46201;

pub const COMP_GIC_A: u32 = 1;
pub const COMP_GIC_MAX: u32 = 1;

pub const COMP_GIC_1MIN_A: u32 = 1;
pub const COMP_GIC_1MIN_MAX: u32 = 1;

pub const COMP_IMAGE_DXDT: u32 = 1;
pub const COMP_IMAGE_MAX: u32 = 1;

pub const COMP_IGETS_G: u32 = 1;
pub const COMP_IGETS_MAX: u32 = 1;

pub const COMP_ISSLIS_FLASH_RAD: u32 = 1;
pub const COMP_ISSLIS_MAX: u32 = 1;

pub const COMP_LISOTD_FLASH_RAD: u32 = 1;
pub const COMP_LISOTD_MAX: u32 = 1;

pub const COMP_TRMMLIS_FLASH_RAD: u32 = 1;
pub const COMP_TRMMLIS_MAX: u32 = 1;

pub const COMP_GLML1B_FLASH_ENERGY: u32 = 1;
pub const COMP_GLML1B_MAX: u32 = 1;

pub const COMP_GLML2_FLASH_ENERGY: u32 = 1;
pub const COMP_GLML2_MAX: u32 = 1;

pub const COMP_ARGO_DOXY: u32 = 1;
pub const COMP_ARGO_NITRATE: u32 = 2;
pub const COMP_ARGO_CHLA: u32 = 3;
pub const COMP_ARGO_BBP700: u32 = 4;
pub const COMP_ARGO_PH_TOTAL: u32 = 5;
pub const COMP_ARGO_MAX: u32 = 5;

pub const COMP_SMG_N_NEZ: u32 = 1;
pub const COMP_SMG_E_NEZ: u32 = 2;
pub const COMP_SMG_Z_NEZ: u32 = 3;
pub const COMP_SMG_N_GEO: u32 = 4;
pub const COMP_SMG_E_GEO: u32 = 5;
pub const COMP_SMG_Z_GEO: u32 = 6;
pub const COMP_SMG_MAX: u32 = 6;

pub const COMP_GHCN_TMAX: u32 = 1;
pub const COMP_GHCN_TMIN: u32 = 2;
pub const COMP_GHCN_PRCP: u32 = 3;
pub const COMP_GHCN_SNOW: u32 = 4;
pub const COMP_GHCN_SNWD: u32 = 5;
pub const COMP_GHCN_MAX: u32 = 5;

pub const COMP_GSOD_TEMP: u32 = 1;
pub const COMP_GSOD_DEWP: u32 = 2;
pub const COMP_GSOD_SLP: u32 = 3;
pub const COMP_GSOD_WDSP: u32 = 4;
pub const COMP_GSOD_GUST: u32 = 5;
pub const COMP_GSOD_TMAX: u32 = 6;
pub const COMP_GSOD_TMIN: u32 = 7;
pub const COMP_GSOD_PRCP: u32 = 8;
pub const COMP_GSOD_MAX: u32 = 8;

pub const COMP_ISD_TEMP: u32 = 1;
pub const COMP_ISD_DEWP: u32 = 2;
pub const COMP_ISD_SLP: u32 = 3;
pub const COMP_ISD_WDIR: u32 = 4;
pub const COMP_ISD_WSPD: u32 = 5;
pub const COMP_ISD_MAX: u32 = 5;

pub const COMP_CDM_MAX: u32 = crate::copernicus::VARIABLE_COUNT;

pub const COMP_DCDB_DEPTH: u32 = 1;
pub const COMP_DCDB_MAX: u32 = 1;

pub const COMP_KEO_TEMP: u32 = 1;
pub const COMP_KEO_PSAL: u32 = 2;
pub const COMP_KEO_UCUR: u32 = 3;
pub const COMP_KEO_VCUR: u32 = 4;
pub const COMP_KEO_MAX: u32 = 4;

pub const COMP_WOD_TEMP: u32 = 1;
pub const COMP_WOD_PSAL: u32 = 2;
pub const COMP_WOD_DOXY: u32 = 3;
pub const COMP_WOD_MAX: u32 = 3;

pub const COMP_HINET_U: u32 = 1;
pub const COMP_HINET_E: u32 = 2;
pub const COMP_HINET_N: u32 = 3;
pub const COMP_HINET_MAX: u32 = 3;

pub const COMP_COSMIC_REFRACT: u32 = 1;
pub const COMP_COSMIC_TEMP: u32 = 2;
pub const COMP_COSMIC_PRES: u32 = 3;
pub const COMP_COSMIC_MAX: u32 = 3;
pub const COMP_ONC_PSD: u32 = 1;
pub const COMP_ONC_MAX: u32 = 1;

pub const COMP_NXR_REF: u32 = 1;
pub const COMP_NXR_VEL: u32 = 2;
pub const COMP_NXR_SW: u32 = 3;
pub const COMP_NXR_MAX: u32 = 3;

pub const COMP_USCRN_TEMP: u32 = 1;
pub const COMP_USCRN_MAX: u32 = 1;

pub const COMP_OSM_TEMP: u32 = 1;
pub const COMP_OSM_MAX: u32 = 1;

pub const COMP_OSM_PBF_NODE: u32 = 1;
pub const COMP_OSM_PBF_MAX: u32 = 1;

pub const COMP_CHAMP_DENS: u32 = 1;

pub const COMP_LAS_X: u32 = 1;
pub const COMP_LAS_Y: u32 = 2;
pub const COMP_LAS_Z: u32 = 3;
pub const COMP_LAS_INTENSITY: u32 = 4;
pub const COMP_LAS_CLASSIFICATION: u32 = 5;
pub const COMP_LAS_MAX: u32 = 5;

pub const COMP_KYOTO_PRESSURE: u32 = 1;
pub const COMP_KYOTO_MAX: u32 = 1;

pub const COMP_HFR_U: u32 = 1;
pub const COMP_HFR_V: u32 = 2;
pub const COMP_HFR_MAX: u32 = 2;

pub const COMP_IAGA_X: u32 = 1;
pub const COMP_IAGA_Y: u32 = 2;
pub const COMP_IAGA_Z: u32 = 3;
pub const COMP_IAGA_F: u32 = 4;
pub const COMP_IAGA_H: u32 = 5;
pub const COMP_IAGA_D: u32 = 6;

pub const COMP_TOAR_O3: u32 = 1;
pub const COMP_TOAR_MAX: u32 = 1;

pub const COMP_OGM_TEMP: u32 = 1;
pub const COMP_OGM_DEWP: u32 = 2;
pub const COMP_OGM_WSPD: u32 = 3;
pub const COMP_OGM_SLP: u32 = 4;
pub const COMP_OGM_MAX: u32 = 4;

pub const COMP_NOHR_SNOWFALL: u32 = 1;
pub const COMP_NOHR_MAX: u32 = 1;

pub const COMP_GOSAT_FOCUS_BAND1: u32 = 1;
pub const COMP_GOSAT_FOCUS_BAND2: u32 = 2;
pub const COMP_GOSAT_FOCUS_BAND3: u32 = 3;
pub const COMP_GOSAT_WIDE_BAND1: u32 = 4;
pub const COMP_GOSAT_WIDE_BAND2: u32 = 5;
pub const COMP_GOSAT_WIDE_BAND3: u32 = 6;
pub const COMP_GOSAT_MAX: u32 = 6;

pub const COMP_ESACCI_SST: u32 = 1;

pub const COMP_ERSSTV5: u32 = 1;

pub const COMP_HADISST: u32 = 1;

pub const COMP_EAGLEI_CUSTOMERS_OUT: u32 = 1;
pub const COMP_EAGLEI_MAX: u32 = 1;

pub const COMP_GOEV_DURATION_H: u32 = 1;
pub const COMP_GOEV_MAX_CUSTOMERS: u32 = 2;
pub const COMP_GOEV_MAX: u32 = 3;

pub const COMP_KPVT_MAP_VALUE: u32 = 1;
pub const COMP_KPVT_MAP_MAX: u32 = 1;

pub const COMP_MWO_MP_BLOS: u32 = 1;
pub const COMP_MWO_MP_MAX: u32 = 1;
pub const COMP_MWO_DP_VLOS: u32 = 1;
pub const COMP_MWO_DP_MAX: u32 = 1;

pub const COMP_ASCAT_WSPD: u32 = 1;
pub const COMP_ASCAT_WDIR: u32 = 2;
pub const COMP_ASCAT_MAX: u32 = 2;

pub const COMP_CSES_DENS: u32 = 1;
pub const COMP_CSES_TEMP: u32 = 2;
pub const COMP_CSES_UP: u32 = 3;
pub const COMP_CSES_UF: u32 = 4;
pub const COMP_CSES_MAX: u32 = 4;

pub const COMP_CSES_EFD_ULF_EX: u32 = 1;
pub const COMP_CSES_EFD_ULF_EY: u32 = 2;
pub const COMP_CSES_EFD_ULF_EZ: u32 = 3;
pub const COMP_CSES_EFD_ELF_EX: u32 = 4;
pub const COMP_CSES_EFD_ELF_EY: u32 = 5;
pub const COMP_CSES_EFD_ELF_EZ: u32 = 6;
pub const COMP_CSES_EFD_VLF_EX: u32 = 7;
pub const COMP_CSES_EFD_VLF_EY: u32 = 8;
pub const COMP_CSES_EFD_VLF_EZ: u32 = 9;
pub const COMP_CSES_EFD_MAX: u32 = 9;

pub const COMP_CSES_HPM_FG2_X: u32 = 1;
pub const COMP_CSES_HPM_FG2_Y: u32 = 2;
pub const COMP_CSES_HPM_FG2_Z: u32 = 3;
pub const COMP_CSES_HPM_MAX: u32 = 3;

pub const COMP_CSES_SCM_ULF_X: u32 = 1;
pub const COMP_CSES_SCM_ULF_Y: u32 = 2;
pub const COMP_CSES_SCM_ULF_Z: u32 = 3;
pub const COMP_CSES_SCM_MAX: u32 = 3;

#[derive(Debug)]
pub struct GeoRec {
    pub t: f64,
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
    pub freq: f64,
    pub bin_width: f64,
    pub val: f64,
    pub comp: u32,
    pub station: u32,
}

pub struct GbcoRec {
    pub lat: f64,
    pub lon: f64,
    pub elev: f64,
}

pub const WIRE_TSV_HEADER: &str =
    "tdb_s\tx_icrs_m\ty_icrs_m\tz_icrs_m\tvalue\tttl_s\tcadence_s\tkernel_id\tforce_id\tflag";

pub const GEO_REC_TSV_HEADER: &str =
    "t_tdb_s\tlat_deg\tlon_deg\talt_m\tfreq_hz\tbin_width\tvalue\tcomp\tstation";

pub fn write_wire_tsv(records: &[[f64; 26]]) -> Option<String> {
    let mut out = String::from(WIRE_TSV_HEADER);
    out.push('\n');
    for r in records {
        let cols = [r[4], r[0], r[1], r[2], r[3], r[5], r[6], r[8], r[9], r[25]];
        if cols.iter().any(|v| !v.is_finite()) {
            return None;
        }
        for (i, v) in cols.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            out.push_str(&format!("{v}"));
        }
        out.push('\n');
    }
    Some(out)
}

pub fn parse_wire_tsv(text: &str) -> Option<Vec<[f64; 26]>> {
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != WIRE_TSV_HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 10 {
            return None;
        }
        let mut vals = [0.0f64; 10];
        for (i, col) in cols.iter().enumerate() {
            let v = col.trim().parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            vals[i] = v;
        }
        let mut r = [0.0f64; 26];
        r[4] = vals[0];
        r[0] = vals[1];
        r[1] = vals[2];
        r[2] = vals[3];
        r[3] = vals[4];
        r[5] = vals[5];
        r[6] = vals[6];
        r[8] = vals[7];
        r[9] = vals[8];
        r[25] = vals[9];
        out.push(r);
    }
    Some(out)
}

pub fn write_geo_records_tsv(records: &[GeoRec]) -> Option<String> {
    let mut out = String::from(GEO_REC_TSV_HEADER);
    out.push('\n');
    for r in records {
        let nums = [r.t, r.lat, r.lon, r.alt, r.freq, r.bin_width, r.val];
        if nums.iter().any(|v| !v.is_finite()) {
            return None;
        }
        for (i, v) in nums.iter().enumerate() {
            if i > 0 {
                out.push('\t');
            }
            out.push_str(&format!("{v}"));
        }
        out.push_str(&format!("\t{}\t{}\n", r.comp, r.station));
    }
    Some(out)
}

pub fn parse_geo_records_tsv(text: &str) -> Option<Vec<GeoRec>> {
    let mut lines = text.lines();
    let header = lines.next()?;
    if header.trim_end_matches('\r') != GEO_REC_TSV_HEADER {
        return None;
    }
    let mut out = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() != 9 {
            return None;
        }
        let mut nums = [0.0f64; 7];
        for (i, col) in cols.iter().take(7).enumerate() {
            let v = col.trim().parse::<f64>().ok()?;
            if !v.is_finite() {
                return None;
            }
            nums[i] = v;
        }
        let comp = cols[7].trim().parse::<u32>().ok()?;
        let station = cols[8].trim().parse::<u32>().ok()?;
        out.push(GeoRec {
            t: nums[0],
            lat: nums[1],
            lon: nums[2],
            alt: nums[3],
            freq: nums[4],
            bin_width: nums[5],
            val: nums[6],
            comp,
            station,
        });
    }
    Some(out)
}

pub fn magic_of(format: &str) -> Option<[u8; 4]> {
    match format {
        "bgr_infrasound" => Some(MAGIC_BGR),
        "noaa_nrs_psd" => Some(MAGIC_NRS),
        "superdarn_fitacf" => Some(MAGIC_SDARN),
        "superdarn_rawacf" => Some(MAGIC_SDRAW),
        "argo_bgc" => Some(MAGIC_ARGO),
        "fdsn_waveform" => Some(MAGIC_FDSN),
        "ceein_infrasound" => Some(MAGIC_CEIN),
        "iers_eop_c04_lod" => Some(MAGIC_IERS_LOD),
        "black_marble_vnp46a3_nightlight" => Some(MAGIC_VNP46A3),
        "epa_aqs_pm25" => Some(MAGIC_EPA_AQS),
        "epa_aqs_voc" => Some(MAGIC_EPA_AQS_VOC),
        "fmi_gic" => Some(MAGIC_GIC),
        "fmi_gic_1min" => Some(MAGIC_GIC),
        "fmi_image_mag" => Some(MAGIC_IMAGE),
        "igets" => Some(MAGIC_IGETS),
        "hinet" => Some(MAGIC_HINET),
        "iss_lis" => Some(MAGIC_ISSLIS),
        "lis_otd" => Some(MAGIC_LISOTD),
        "trmm_lis" => Some(MAGIC_TRMMLIS),
        "glm_l1b" => Some(MAGIC_GLML1B),
        "glm_l2" => Some(MAGIC_GLML2),
        "supermag_1m" => Some(MAGIC_SMG),
        "iaga_text" => Some(MAGIC_IAGA),
        "noaa_ghcn_d" => Some(MAGIC_GHCN),
        "noaa_gsod" => Some(MAGIC_GSOD),
        "noaa_isd" => Some(MAGIC_ISD),
        "copernicus_cdm_obs" => Some(MAGIC_CDM),
        "noaa_dcdb_bathymetry" => Some(MAGIC_DCDB),
        "noaa_keo_papa" => Some(MAGIC_KEO),
        "noaa_wod" => Some(MAGIC_WOD),
        "cosmic_ro" => Some(MAGIC_COSMIC),
        "onc_hydrophone_psd" => Some(MAGIC_ONC),
        "nexrad_level2" => Some(MAGIC_NXR),
        "us_crn_hourly" => Some(MAGIC_USCRN),
        "gdp_drifter" => Some(MAGIC_GDP),
        "champ_plpt" => Some(MAGIC_CHAMP),
        "champ_mag" => Some(MAGIC_CHAMPM),
        "ooi_pco2" => Some(MAGIC_OOI),
        "las" => Some(MAGIC_LAS),
        "kyoto_pressure" => Some(MAGIC_KYOTO),
        "hfrnet_rtv" => Some(MAGIC_HFR),
        "emodnet_hfr" => Some(MAGIC_HFR),
        "opensensemap_temperatur" => Some(MAGIC_OSM),
        "osm_nodes" => Some(MAGIC_OSM_PBF),
        "toar_surface_o3" => Some(MAGIC_TOAR),
        "ogimet_synop" => Some(MAGIC_OGM),
        "nohrsc_snowfall" => Some(MAGIC_NOHR),
        "decaps_dr2_stars" => Some(MAGIC_DECAPS),
        "gosat_tanso3" => Some(MAGIC_GOSAT),
        "esacci_sst_l4_cdr3" => Some(MAGIC_ESACCI_SST),
        "hadisst_sst" => Some(MAGIC_HADISST),
        "ascat_wind" => Some(MAGIC_ASCAT),
        "cses_lap" => Some(MAGIC_CSES_LAP),
        "cses_efd" => Some(MAGIC_CSES_EFD),
        "cses_hpm" => Some(MAGIC_CSES_HPM),
        "cses_scm" => Some(MAGIC_CSES_SCM),
        "eionet_cdr" => Some(MAGIC_EIONET_CDR),
        "eaglei_outage" => Some(MAGIC_EAGLEI),
        "grid_outage_event" => Some(MAGIC_GOEV),
        "kpvt_synoptic_grid" => Some(MAGIC_KPVT_MAP),
        "mwo_mag_mp" => Some(MAGIC_MWO_MAP),
        "mwo_mag_dp" => Some(MAGIC_MWO_MAP),
        _ => None,
    }
}

pub fn comp_max(format: &str) -> Option<u32> {
    match format {
        "bgr_infrasound" => Some(COMP_BGR_MAX),
        "noaa_nrs_psd" => Some(COMP_NRS_PSD),
        "superdarn_fitacf" => Some(COMP_SDARN_V),
        "superdarn_rawacf" => Some(COMP_SDARN_POWER),
        "argo_bgc" => Some(COMP_ARGO_MAX),
        "fdsn_waveform" => Some(COMP_FDSN_MAX),
        "ceein_infrasound" => Some(COMP_CEIN_MAX),
        "iers_eop_c04_lod" => Some(COMP_IERS_LOD_MAX),
        "black_marble_vnp46a3_nightlight" => Some(COMP_VNP46A3_MAX),
        "epa_aqs_pm25" => Some(COMP_EPA_AQS_MAX),
        "epa_aqs_voc" => Some(COMP_EPA_AQS_VOC_MAX),
        "fmi_gic" => Some(COMP_GIC_MAX),
        "fmi_gic_1min" => Some(COMP_GIC_1MIN_MAX),
        "fmi_image_mag" => Some(COMP_IMAGE_MAX),
        "igets" => Some(COMP_IGETS_MAX),
        "hinet" => Some(COMP_HINET_MAX),
        "iss_lis" => Some(COMP_ISSLIS_MAX),
        "lis_otd" => Some(COMP_LISOTD_MAX),
        "trmm_lis" => Some(COMP_TRMMLIS_MAX),
        "glm_l1b" => Some(COMP_GLML1B_MAX),
        "glm_l2" => Some(COMP_GLML2_MAX),
        "supermag_1m" => Some(COMP_SMG_MAX),
        "iaga_text" => Some(COMP_IAGA_D),
        "noaa_ghcn_d" => Some(COMP_GHCN_MAX),
        "noaa_gsod" => Some(COMP_GSOD_MAX),
        "noaa_isd" => Some(COMP_ISD_MAX),
        "copernicus_cdm_obs" => Some(COMP_CDM_MAX),
        "noaa_dcdb_bathymetry" => Some(COMP_DCDB_MAX),
        "noaa_keo_papa" => Some(COMP_KEO_MAX),
        "noaa_wod" => Some(COMP_WOD_MAX),
        "cosmic_ro" => Some(COMP_COSMIC_MAX),
        "onc_hydrophone_psd" => Some(COMP_ONC_MAX),
        "nexrad_level2" => Some(COMP_NXR_MAX),
        "us_crn_hourly" => Some(COMP_USCRN_MAX),
        "gdp_drifter" => Some(crate::gdp_drifter::COMP_SST),
        "champ_plpt" => Some(COMP_CHAMP_DENS),
        "las" => Some(COMP_LAS_MAX),
        "kyoto_pressure" => Some(COMP_KYOTO_MAX),
        "hfrnet_rtv" => Some(COMP_HFR_MAX),
        "emodnet_hfr" => Some(COMP_HFR_MAX),
        "opensensemap_temperatur" => Some(COMP_OSM_MAX),
        "osm_nodes" => Some(COMP_OSM_PBF_MAX),
        "toar_surface_o3" => Some(COMP_TOAR_MAX),
        "ogimet_synop" => Some(COMP_OGM_MAX),
        "nohrsc_snowfall" => Some(COMP_NOHR_MAX),
        "decaps_dr2_stars" => Some(crate::decaps::COMP_MAX),
        "gosat_tanso3" => Some(COMP_GOSAT_MAX),
        "esacci_sst_l4_cdr3" => Some(COMP_ESACCI_SST),
        "ersstv5_nino34" => Some(COMP_ERSSTV5),
        "hadisst_sst" => Some(COMP_HADISST),
        "ascat_wind" => Some(COMP_ASCAT_MAX),
        "cses_lap" => Some(COMP_CSES_MAX),
        "cses_efd" => Some(COMP_CSES_EFD_MAX),
        "cses_hpm" => Some(COMP_CSES_HPM_MAX),
        "cses_scm" => Some(COMP_CSES_SCM_MAX),
        "eionet_cdr" => Some(crate::archivar::eionet_cdr::COMP_MAX),
        "eaglei_outage" => Some(COMP_EAGLEI_MAX),
        "grid_outage_event" => Some(COMP_GOEV_MAX),
        "kpvt_synoptic_grid" => Some(COMP_KPVT_MAP_MAX),
        "mwo_mag_mp" => Some(COMP_MWO_MP_MAX),
        "mwo_mag_dp" => Some(COMP_MWO_DP_MAX),
        _ => None,
    }
}

pub fn pack_iaga(code: &str) -> Option<u32> {
    let b = code.as_bytes();
    if b.len() != 3
        || !b
            .iter()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return None;
    }
    Some((b[0] as u32) | (b[1] as u32) << 8 | (b[2] as u32) << 16)
}

pub fn iaga_of(station: u32) -> Option<String> {
    let c = |i: u32| ((station >> (8 * i)) & 0xff) as u8;
    let cs = [c(0), c(1), c(2)];
    if !cs
        .iter()
        .all(|x| x.is_ascii_uppercase() || x.is_ascii_digit())
    {
        return None;
    }
    String::from_utf8(cs.to_vec()).ok()
}

pub fn smg_record_bytes(r: &GeoRec) -> [u8; SMG_REC_BYTES] {
    let mut b = [0u8; SMG_REC_BYTES];
    b[0..8].copy_from_slice(&r.t.to_le_bytes());
    b[8..16].copy_from_slice(&r.lat.to_le_bytes());
    b[16..24].copy_from_slice(&r.lon.to_le_bytes());
    b[24..32].copy_from_slice(&r.alt.to_le_bytes());
    b[32..40].copy_from_slice(&r.freq.to_le_bytes());
    b[40..48].copy_from_slice(&r.bin_width.to_le_bytes());
    b[48..56].copy_from_slice(&r.val.to_le_bytes());
    b[56..60].copy_from_slice(&r.comp.to_le_bytes());
    b[60..64].copy_from_slice(&r.station.to_le_bytes());
    b
}

pub fn smg_record_at(bytes: &[u8], idx: usize) -> Option<GeoRec> {
    let start = idx.checked_mul(SMG_REC_BYTES)?;
    let s = bytes.get(start..start + SMG_REC_BYTES)?;
    let f64_of = |r: std::ops::Range<usize>| {
        s.get(r)
            .and_then(|x| x.try_into().ok())
            .map(f64::from_le_bytes)
    };
    Some(GeoRec {
        t: f64_of(0..8)?,
        lat: f64_of(8..16)?,
        lon: f64_of(16..24)?,
        alt: f64_of(24..32)?,
        freq: f64_of(32..40)?,
        bin_width: f64_of(40..48)?,
        val: f64_of(48..56)?,
        comp: u32::from_le_bytes(s.get(56..60)?.try_into().ok()?),
        station: u32::from_le_bytes(s.get(60..64)?.try_into().ok()?),
    })
}

pub fn write_bin(magic: [u8; 4], records: &[GeoRec]) -> Vec<u8> {
    let smg = magic == MAGIC_SMG || magic == MAGIC_IAGA;
    let rec = if smg { SMG_REC_BYTES } else { REC_BYTES };
    let mut buf = Vec::with_capacity(8 + records.len() * rec);
    buf.extend_from_slice(&magic);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        if smg {
            buf.extend_from_slice(&smg_record_bytes(r));
        } else {
            buf.extend_from_slice(&r.t.to_le_bytes());
            buf.extend_from_slice(&r.lat.to_le_bytes());
            buf.extend_from_slice(&r.lon.to_le_bytes());
            buf.extend_from_slice(&r.alt.to_le_bytes());
            buf.extend_from_slice(&r.freq.to_le_bytes());
            buf.extend_from_slice(&r.bin_width.to_le_bytes());
            buf.extend_from_slice(&r.val.to_le_bytes());
            buf.extend_from_slice(&r.comp.to_le_bytes());
        }
    }
    buf
}

pub fn parse_bin(magic: [u8; 4], bytes: &[u8]) -> Option<Vec<GeoRec>> {
    if bytes.len() < 8 || bytes[0..4] != magic {
        return None;
    }
    if magic == MAGIC_DECAPS {
        return None;
    }
    if magic == MAGIC_GDP {
        return crate::gdp_drifter::parse_bin(bytes).map(|r| crate::gdp_drifter::to_geo(&r));
    }
    let smg = magic == MAGIC_SMG || magic == MAGIC_IAGA;
    let rec = if smg { SMG_REC_BYTES } else { REC_BYTES };
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if n > (bytes.len() - 8) / rec {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let t = f64_of(off)?;
        off += 8;
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let alt = f64_of(off)?;
        off += 8;
        let freq = f64_of(off)?;
        off += 8;
        let bin_width = f64_of(off)?;
        off += 8;
        let val = f64_of(off)?;
        off += 8;
        let comp = u32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?);
        off += 4;
        let station = if smg {
            let s = u32::from_le_bytes(bytes.get(off..off + 4)?.try_into().ok()?);
            off += 4;
            s
        } else {
            0
        };
        out.push(GeoRec {
            t,
            lat,
            lon,
            alt,
            freq,
            bin_width,
            val,
            comp,
            station,
        });
    }
    Some(out)
}

pub fn verify_bin(magic: [u8; 4], bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 8 || bytes[0..4] != magic {
        return None;
    }
    let smg = magic == MAGIC_SMG || magic == MAGIC_IAGA;
    let rec = if smg { SMG_REC_BYTES } else { REC_BYTES };
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if n > (bytes.len() - 8) / rec {
        return None;
    }
    let mut prev_t: Option<f64> = None;
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let t = f64_of(off)?;
        off += 8;
        off += 8;
        off += 8;
        off += 8;
        off += 8;
        off += 8;
        let val = f64_of(off)?;
        off += 8;
        off += 4;
        if smg {
            off += 4;
        }
        if !t.is_finite() || !val.is_finite() {
            return None;
        }
        if let Some(p) = prev_t
            && t < p
        {
            return None;
        }
        prev_t = Some(t);
    }
    Some(n)
}

pub fn write_gbco(records: &[GbcoRec]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + records.len() * GBCO_REC_BYTES);
    buf.extend_from_slice(&MAGIC_GBCO);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        buf.extend_from_slice(&r.lat.to_le_bytes());
        buf.extend_from_slice(&r.lon.to_le_bytes());
        buf.extend_from_slice(&r.elev.to_le_bytes());
    }
    buf
}

pub fn parse_gbco(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC_GBCO {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * GBCO_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let elev = f64_of(off)?;
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !elev.is_finite() {
            return None;
        }
        out.push(GbcoRec { lat, lon, elev });
    }
    Some(out)
}

pub fn parse_slab2(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC_SLB2 {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * GBCO_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let elev = f64_of(off)?;
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !elev.is_finite() {
            return None;
        }
        out.push(GbcoRec { lat, lon, elev });
    }
    Some(out)
}

pub fn write_gmr(records: &[GbcoRec]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + records.len() * GBCO_REC_BYTES);
    buf.extend_from_slice(&MAGIC_GMR);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        buf.extend_from_slice(&r.lat.to_le_bytes());
        buf.extend_from_slice(&r.lon.to_le_bytes());
        buf.extend_from_slice(&r.elev.to_le_bytes());
    }
    buf
}

pub fn parse_gmr(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC_GMR {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * GBCO_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let elev = f64_of(off)?;
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !elev.is_finite() {
            return None;
        }
        out.push(GbcoRec { lat, lon, elev });
    }
    Some(out)
}

pub fn parse_geotiff_elevation(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    let img = crate::archivar::tiff::parse_tiff(bytes)?;
    if img.pixels.is_empty() || img.samples_per_pixel == 0 {
        return None;
    }
    let first_bits = *img.bits_per_sample.first()?;
    if first_bits != 32 {
        return None;
    }
    let geo = img.geo.as_ref()?;
    let mut bytes_per_pixel = 0usize;
    for &b in &img.bits_per_sample {
        if b % 8 != 0 {
            return None;
        }
        bytes_per_pixel += (b / 8) as usize;
    }
    if bytes_per_pixel == 0 {
        return None;
    }
    let width = img.width as usize;
    let height = img.height as usize;
    let expected = width
        .checked_mul(bytes_per_pixel)
        .and_then(|row| row.checked_mul(height))?;
    if img.pixels.len() < expected {
        return None;
    }
    let mut recs = Vec::new();
    for row in 0..height {
        for col in 0..width {
            let lon = geo.x0 + (col as f64 + 0.5) * geo.dx;
            let lat = geo.y0 + (row as f64 + 0.5) * geo.dy;
            if !lat.is_finite()
                || !lon.is_finite()
                || !(-90.0..=90.0).contains(&lat)
                || !(-180.0..=180.0).contains(&lon)
            {
                continue;
            }
            let off = (row * width + col) * bytes_per_pixel;
            let Some(v) = img.pixels.get(off..off + 4) else {
                continue;
            };
            let Ok(b) = <[u8; 4]>::try_from(v) else {
                continue;
            };
            let elev = f32::from_le_bytes(b);
            if !elev.is_finite() {
                continue;
            }
            recs.push(GbcoRec {
                lat,
                lon,
                elev: elev as f64,
            });
        }
    }
    (!recs.is_empty()).then_some(recs)
}

pub fn write_emod(records: &[GbcoRec]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + records.len() * GBCO_REC_BYTES);
    buf.extend_from_slice(&MAGIC_EMOD);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        buf.extend_from_slice(&r.lat.to_le_bytes());
        buf.extend_from_slice(&r.lon.to_le_bytes());
        buf.extend_from_slice(&r.elev.to_le_bytes());
    }
    buf
}

pub fn parse_emod(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC_EMOD {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * GBCO_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let elev = f64_of(off)?;
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !elev.is_finite() {
            return None;
        }
        out.push(GbcoRec { lat, lon, elev });
    }
    Some(out)
}

pub fn write_ocs(records: &[GbcoRec]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(8 + records.len() * GBCO_REC_BYTES);
    buf.extend_from_slice(&MAGIC_OCS);
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for r in records {
        buf.extend_from_slice(&r.lat.to_le_bytes());
        buf.extend_from_slice(&r.lon.to_le_bytes());
        buf.extend_from_slice(&r.elev.to_le_bytes());
    }
    buf
}

pub fn parse_ocs(bytes: &[u8]) -> Option<Vec<GbcoRec>> {
    if bytes.len() < 8 || bytes[0..4] != MAGIC_OCS {
        return None;
    }
    let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    if bytes.len() != 8 + n * GBCO_REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    let mut off = 8usize;
    for _ in 0..n {
        let f64_of = |off: usize| {
            bytes
                .get(off..off + 8)
                .and_then(|b| b.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let lat = f64_of(off)?;
        off += 8;
        let lon = f64_of(off)?;
        off += 8;
        let elev = f64_of(off)?;
        off += 8;
        if !lat.is_finite() || !lon.is_finite() || !elev.is_finite() {
            return None;
        }
        out.push(GbcoRec { lat, lon, elev });
    }
    Some(out)
}

pub struct DhmStage {
    pub name: Option<String>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub series: Vec<(f64, f64)>,
}

fn number_after(seg: &str, key: &str) -> Option<f64> {
    seg.split(key)
        .nth(1)?
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .find(|s| !s.is_empty())?
        .parse::<f64>()
        .ok()
}

pub fn parse_dhm_stage(body: &str, station_id: u32) -> Option<DhmStage> {
    let start = body.find("const data = [")?;
    let end = body[start..]
        .find(" || [];")
        .map(|e| start + e)
        .or_else(|| body[start..].find("];").map(|e| start + e))?;
    let blob = &body[start + "const data = [".len()..end];
    for seg in blob.split("\"id\":").skip(1) {
        let id: u32 = seg
            .split(|c: char| !c.is_ascii_digit())
            .next()?
            .parse()
            .ok()?;
        if id != station_id {
            continue;
        }
        let name = seg
            .split("\"name\":\"")
            .nth(1)
            .and_then(|n| n.split('"').next())
            .map(|s| s.to_string());
        let lat = number_after(seg, "\"latitude\":");
        let lon = number_after(seg, "\"longitude\":");
        let ts = seg.split("\"timeSeries\":[").nth(1)?;
        let mut series = Vec::new();
        for m in ts.split(",[") {
            let nums: Vec<f64> = m
                .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
                .filter(|s| !s.is_empty())
                .take(2)
                .filter_map(|s| s.parse::<f64>().ok())
                .collect();
            if nums.len() >= 2 && nums[0].is_finite() && nums[1].is_finite() {
                series.push((nums[0] / 1000.0, nums[1]));
            }
        }
        if series.is_empty() {
            return None;
        }
        return Some(DhmStage {
            name,
            lat,
            lon,
            series,
        });
    }
    None
}

pub fn parse_axis_value_text(text: &str) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut tokens = trimmed.split_whitespace();
        let (Some(t), Some(v)) = (tokens.next(), tokens.next()) else {
            continue;
        };
        let (Ok(t), Ok(v)) = (t.parse::<f64>(), v.parse::<f64>()) else {
            continue;
        };
        if t.is_finite() && v.is_finite() {
            out.push((t, v));
        }
    }
    out
}

pub fn parse_axis_position_value_text(text: &str) -> Vec<(f64, f64, f64, f64, &str)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut tokens = trimmed.split_whitespace();
        let (Some(t), Some(v), Some(unit), Some(lat), Some(lon)) = (
            tokens.next(),
            tokens.next(),
            tokens.next(),
            tokens.next(),
            tokens.next(),
        ) else {
            continue;
        };
        let (Ok(t), Ok(v)) = (t.parse::<f64>(), v.parse::<f64>()) else {
            continue;
        };
        let (Ok(lat), Ok(lon)) = (lat.parse::<f64>(), lon.parse::<f64>()) else {
            continue;
        };
        if t.is_finite() && v.is_finite() && lat.is_finite() && lon.is_finite() {
            out.push((t, lat, lon, v, unit));
        }
    }
    out
}

pub struct Kc2gStationRow {
    pub unix: f64,
    pub lat: f64,
    pub lon: f64,
    pub values: Vec<(String, f64)>,
}

pub fn parse_kc2g_stations(text: &str) -> Vec<Kc2gStationRow> {
    let split = crate::archivar::extract::split_csv_line;
    let mut lines = text.lines().filter(|l| {
        let t = l.trim();
        !t.is_empty() && !t.starts_with('#')
    });
    let Some(header_line) = lines.next() else {
        return Vec::new();
    };
    let headers = split(header_line);
    let col = |name: &str| {
        headers
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(name))
    };
    let (Some(lat_i), Some(lon_i), Some(time_i)) =
        (col("lat_deg"), col("lon_deg"), col("time_unix"))
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in lines {
        let cells = split(line);
        if cells.len() != headers.len() {
            continue;
        }
        let num = |i: usize| -> Option<f64> {
            cells
                .get(i)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        let (Some(lat), Some(lon), Some(unix)) = (num(lat_i), num(lon_i), num(time_i)) else {
            continue;
        };
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            continue;
        }
        let mut values = Vec::new();
        for (i, h) in headers.iter().enumerate() {
            if i == lat_i || i == lon_i || i == time_i || h.trim().eq_ignore_ascii_case("code") {
                continue;
            }
            if let Some(v) = num(i) {
                values.push((h.trim().to_string(), v));
            }
        }
        out.push(Kc2gStationRow {
            unix,
            lat,
            lon,
            values,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let records = vec![
            GeoRec {
                t: 123456789.0,
                lat: -67.6,
                lon: 62.87,
                alt: 60.0,
                freq: crate::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::spectral::SPECTRAL_NO_BAND,
                val: 30.45786,
                comp: COMP_BGR_AZIM,
                station: 0,
            },
            GeoRec {
                t: 123456849.0,
                lat: -67.6,
                lon: 62.87,
                alt: 60.0,
                freq: crate::spectral::SPECTRAL_NO_BAND,
                bin_width: crate::spectral::SPECTRAL_NO_BAND,
                val: 355.75248,
                comp: COMP_BGR_VAPP,
                station: 0,
            },
        ];
        let bytes = write_bin(MAGIC_BGR, &records);
        let parsed = parse_bin(MAGIC_BGR, &bytes).unwrap();
        assert_eq!(parsed.len(), records.len());
        for (a, b) in parsed.iter().zip(records.iter()) {
            assert_eq!(a.t, b.t);
            assert_eq!(a.lat, b.lat);
            assert_eq!(a.lon, b.lon);
            assert_eq!(a.alt, b.alt);
            assert_eq!(a.freq, b.freq);
            assert_eq!(a.val, b.val);
            assert_eq!(a.comp, b.comp);
        }
    }

    #[test]
    fn rejects_foreign_bytes() {
        assert!(parse_bin(MAGIC_BGR, b"X").is_none());
        assert!(parse_bin(MAGIC_BGR, b"BGR1abc").is_none());
        assert!(parse_bin(MAGIC_BGR, b"NRS1").is_none());
    }

    #[test]
    fn supermag_station_roundtrip_and_iaga() {
        let rec = GeoRec {
            t: 753_440_003.0,
            lat: 69.66,
            lon: 18.94,
            alt: 0.0,
            freq: crate::spectral::SPECTRAL_NO_BAND,
            bin_width: 60.0,
            val: -177.9,
            comp: COMP_SMG_N_NEZ,
            station: pack_iaga("TRO").unwrap(),
        };
        let bytes = write_bin(MAGIC_SMG, &[rec]);
        assert_eq!(bytes.len(), 8 + SMG_REC_BYTES);
        let parsed = parse_bin(MAGIC_SMG, &bytes).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(iaga_of(parsed[0].station).as_deref(), Some("TRO"));
        assert_eq!(parsed[0].val, -177.9);
        assert_eq!(pack_iaga("tro"), None);
        assert_eq!(pack_iaga("TROO"), None);
        assert_eq!(iaga_of(0), None);
    }

    #[test]
    fn iaga_station_survives_the_station_layout() {
        let rec = |station, t| GeoRec {
            t,
            lat: 58.759,
            lon: -94.088,
            alt: 15.0,
            freq: crate::spectral::SPECTRAL_NO_BAND,
            bin_width: 1.0,
            val: 10053.54,
            comp: COMP_IAGA_X,
            station,
        };
        let records = vec![
            rec(pack_iaga("FCC").unwrap(), 1_680_000_000.0),
            rec(pack_iaga("TRO").unwrap(), 1_680_000_001.0),
        ];
        let bytes = write_bin(MAGIC_IAGA, &records);
        assert_eq!(bytes.len(), 8 + 2 * SMG_REC_BYTES);
        let parsed = parse_bin(MAGIC_IAGA, &bytes).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(iaga_of(parsed[0].station).as_deref(), Some("FCC"));
        assert_eq!(iaga_of(parsed[1].station).as_deref(), Some("TRO"));
        assert_eq!(parsed[1].val, 10053.54);
    }

    #[test]
    fn pack_iaga_digit_code_roundtrip() {
        for code in ["T03", "A01", "1AB", "123", "B27", "PG5"] {
            let packed = pack_iaga(code).expect("digit code packs");
            assert_eq!(iaga_of(packed).as_deref(), Some(code));
        }
        assert_eq!(pack_iaga("t03"), None);
        assert_eq!(pack_iaga("T0"), None);
        assert_eq!(pack_iaga("T033"), None);
        assert_eq!(pack_iaga("T-3"), None);
        assert_ne!(pack_iaga("T03"), pack_iaga("TRO"));
        assert_eq!(pack_iaga("TRO"), Some(0x4f5254));
    }

    #[test]
    fn gbco_roundtrip() {
        let records = vec![
            GbcoRec {
                lat: -67.6,
                lon: 62.87,
                elev: 30.0,
            },
            GbcoRec {
                lat: 72.49,
                lon: -156.6,
                elev: -833.0,
            },
        ];
        let bytes = write_gbco(&records);
        let parsed = parse_gbco(&bytes).unwrap();
        assert_eq!(parsed.len(), records.len());
        for (a, b) in parsed.iter().zip(records.iter()) {
            assert_eq!(a.lat, b.lat);
            assert_eq!(a.lon, b.lon);
            assert_eq!(a.elev, b.elev);
        }
    }

    #[test]
    fn gbco_rejects_foreign_bytes() {
        assert!(parse_gbco(b"X").is_none());
        assert!(parse_gbco(b"GBCOabc").is_none());
        assert!(parse_gbco(b"BGR1").is_none());
    }

    #[test]
    fn ocs_roundtrip_and_rejections() {
        let records = vec![GbcoRec {
            lat: 39.2059,
            lon: -76.5178,
            elev: -10.363,
        }];
        let bytes = write_ocs(&records);
        let parsed = parse_ocs(&bytes).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].lat, 39.2059);
        assert_eq!(parsed[0].lon, -76.5178);
        assert_eq!(parsed[0].elev, -10.363);
        assert!(parse_ocs(b"X").is_none());
        assert!(parse_ocs(b"OCS1abc").is_none());
        assert!(parse_ocs(&write_gbco(&records)).is_none());
    }

    #[test]
    fn gmr_roundtrip_and_rejections() {
        let records = vec![
            GbcoRec {
                lat: 40.5,
                lon: -9.5,
                elev: -294.0,
            },
            GbcoRec {
                lat: 41.0,
                lon: -10.0,
                elev: -3657.987,
            },
        ];
        let bytes = write_gmr(&records);
        let parsed = parse_gmr(&bytes).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].lat, 40.5);
        assert_eq!(parsed[0].lon, -9.5);
        assert_eq!(parsed[0].elev, -294.0);
        assert_eq!(parsed[1].elev, -3657.987);
        assert!(parse_gmr(b"X").is_none());
        assert!(parse_gmr(b"GMR1abc").is_none());
        assert!(parse_gmr(&write_ocs(&records)).is_none());
        let nan = write_gmr(&[GbcoRec {
            lat: 40.5,
            lon: -9.5,
            elev: f64::NAN,
        }]);
        assert!(parse_gmr(&nan).is_none());
    }

    #[test]
    fn slab2_roundtrip_and_rejections() {
        fn enc(recs: &[(f64, f64, f64)]) -> Vec<u8> {
            let mut buf = Vec::with_capacity(8 + recs.len() * GBCO_REC_BYTES);
            buf.extend_from_slice(&MAGIC_SLB2);
            buf.extend_from_slice(&(recs.len() as u32).to_le_bytes());
            for (lat, lon, elev) in recs {
                buf.extend_from_slice(&lat.to_le_bytes());
                buf.extend_from_slice(&lon.to_le_bytes());
                buf.extend_from_slice(&elev.to_le_bytes());
            }
            buf
        }
        let bytes = enc(&[(68.0, 161.05, -10500.0), (50.0, 10.0, -30000.0)]);
        let parsed = parse_slab2(&bytes).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].lat, 68.0);
        assert_eq!(parsed[0].lon, 161.05);
        assert_eq!(parsed[0].elev, -10500.0);
        assert_eq!(parsed[1].elev, -30000.0);

        assert!(parse_slab2(b"X").is_none());
        assert!(parse_slab2(b"SLB2abc").is_none());
        let gbco = write_gbco(&[GbcoRec {
            lat: 1.0,
            lon: 2.0,
            elev: 3.0,
        }]);
        assert!(parse_slab2(&gbco).is_none());
        let short = bytes[..bytes.len() - 1].to_vec();
        assert!(parse_slab2(&short).is_none());
        let nan = enc(&[(68.0, 161.05, f64::NAN)]);
        assert!(parse_slab2(&nan).is_none());
    }

    #[test]
    fn rejects_oversized_declared_count_and_non_finite_elevation() {
        let records = vec![GbcoRec {
            lat: 72.49,
            lon: -156.6,
            elev: -833.0,
        }];
        let bytes = write_gbco(&records);
        assert!(parse_gbco(&bytes).is_some());
        let mut short = bytes[..bytes.len() - 1].to_vec();
        let n = u32::from_le_bytes(short[4..8].try_into().unwrap());
        short[4..8].copy_from_slice(&(n + 1).to_le_bytes());
        assert!(parse_gbco(&short).is_none());
        let nan = write_gbco(&[GbcoRec {
            lat: 72.49,
            lon: -156.6,
            elev: f64::NAN,
        }]);
        assert!(parse_gbco(&nan).is_none());
    }

    #[test]
    fn verify_bin_streams_count_and_rejects_disorder() {
        let records = vec![
            GeoRec {
                t: 1.0,
                lat: 1.0,
                lon: 2.0,
                alt: 3.0,
                freq: crate::spectral::SPECTRAL_NO_BAND,
                bin_width: 60.0,
                val: 9.81,
                comp: COMP_IGETS_G,
                station: 0,
            },
            GeoRec {
                t: 2.0,
                lat: 1.0,
                lon: 2.0,
                alt: 3.0,
                freq: crate::spectral::SPECTRAL_NO_BAND,
                bin_width: 60.0,
                val: 9.82,
                comp: COMP_IGETS_G,
                station: 0,
            },
        ];
        let bytes = write_bin(MAGIC_IGETS, &records);
        assert_eq!(verify_bin(MAGIC_IGETS, &bytes), Some(2));
        assert!(verify_bin(MAGIC_IGETS, b"IGT1").is_none());
        assert!(verify_bin(MAGIC_BGR, &bytes).is_none());
        let mut disorder = records;
        disorder[1].t = 0.5;
        let bytes = write_bin(MAGIC_IGETS, &disorder);
        assert!(verify_bin(MAGIC_IGETS, &bytes).is_none());
    }

    #[test]
    fn verify_bin_rejects_non_finite_time_and_value() {
        let mut records = vec![GeoRec {
            t: 1.0,
            lat: 1.0,
            lon: 2.0,
            alt: 3.0,
            freq: crate::spectral::SPECTRAL_NO_BAND,
            bin_width: 60.0,
            val: 9.81,
            comp: COMP_IGETS_G,
            station: 0,
        }];
        records[0].t = f64::NAN;
        assert!(verify_bin(MAGIC_IGETS, &write_bin(MAGIC_IGETS, &records)).is_none());
        records[0].t = 1.0;
        records[0].val = f64::INFINITY;
        assert!(verify_bin(MAGIC_IGETS, &write_bin(MAGIC_IGETS, &records)).is_none());
    }

    #[test]
    fn vnp46a3_nightlight_roundtrip() {
        let magic =
            magic_of("black_marble_vnp46a3_nightlight").expect("the raster format has a magic");
        assert_eq!(magic, MAGIC_VNP46A3);
        assert_eq!(
            comp_max("black_marble_vnp46a3_nightlight"),
            Some(COMP_VNP46A3_MAX)
        );
        assert_ne!(magic, MAGIC_IERS_LOD);
        let records = vec![
            GeoRec {
                t: 1325376600.0,
                lat: 51.5,
                lon: 7.0,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: 12.5,
                comp: COMP_VNP46A3_NIGHTLIGHT,
                station: 0,
            },
            GeoRec {
                t: 1325376600.0,
                lat: -33.87,
                lon: 151.21,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: 0.0,
                comp: COMP_VNP46A3_NIGHTLIGHT,
                station: 0,
            },
        ];
        let bytes = write_bin(magic, &records);
        let parsed = parse_bin(magic, &bytes).unwrap();
        assert_eq!(parsed.len(), records.len());
        for (a, b) in parsed.iter().zip(records.iter()) {
            assert_eq!(a.t, b.t);
            assert_eq!(a.lat, b.lat);
            assert_eq!(a.lon, b.lon);
            assert_eq!(a.val, b.val);
            assert_eq!(a.comp, b.comp);
        }
        assert!(parse_bin(MAGIC_IERS_LOD, &bytes).is_none());
    }

    #[test]
    fn ghsl_raw_has_no_binary_magic() {
        assert_eq!(magic_of("ghsl_built_s"), None);
        assert_eq!(comp_max("ghsl_built_s"), None);
        assert_ne!(MAGIC_GHSL, MAGIC_VNP46A3);
    }

    #[test]
    fn epa_aqs_pm25_roundtrip() {
        let magic = magic_of("epa_aqs_pm25").expect("the station-day format has a magic");
        assert_eq!(magic, MAGIC_EPA_AQS);
        assert_eq!(comp_max("epa_aqs_pm25"), Some(COMP_EPA_AQS_MAX));
        assert_ne!(magic, MAGIC_GHSL);
        let records = vec![
            GeoRec {
                t: 1704067200.0,
                lat: 30.497478,
                lon: -87.880258,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: 3.625,
                comp: COMP_EPA_AQS_PM25,
                station: 0,
            },
            GeoRec {
                t: 1704153600.0,
                lat: 30.497478,
                lon: -87.880258,
                alt: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                val: 0.0,
                comp: COMP_EPA_AQS_PM25,
                station: 0,
            },
        ];
        let bytes = write_bin(magic, &records);
        let parsed = parse_bin(magic, &bytes).unwrap();
        assert_eq!(parsed.len(), records.len());
        for (a, b) in parsed.iter().zip(records.iter()) {
            assert_eq!(a.t, b.t);
            assert_eq!(a.lat, b.lat);
            assert_eq!(a.lon, b.lon);
            assert_eq!(a.val, b.val);
            assert_eq!(a.comp, b.comp);
        }
        assert!(parse_bin(MAGIC_GHSL, &bytes).is_none());
    }

    #[test]
    fn osm_nodes_roundtrip() {
        let magic = magic_of("osm_nodes").expect("the pbf node format has a magic");
        assert_eq!(magic, MAGIC_OSM_PBF);
        assert_eq!(comp_max("osm_nodes"), Some(COMP_OSM_PBF_MAX));
        assert_ne!(magic, MAGIC_OSM);
        let records = vec![GeoRec {
            t: 1700000000.0,
            lat: 43.7384,
            lon: 7.4246,
            alt: 0.0,
            freq: 0.0,
            bin_width: 0.0,
            val: 1.0,
            comp: COMP_OSM_PBF_NODE,
            station: 0,
        }];
        let bytes = write_bin(magic, &records);
        let parsed = parse_bin(magic, &bytes).unwrap();
        assert_eq!(parsed.len(), records.len());
        assert_eq!(parsed[0].lat, records[0].lat);
        assert_eq!(parsed[0].lon, records[0].lon);
        assert_eq!(parsed[0].comp, COMP_OSM_PBF_NODE);
        assert!(parse_bin(MAGIC_OSM, &bytes).is_none());
    }

    #[test]
    fn axis_position_value_text_carries_the_unit_token() {
        let text = "100 0.5 kg/m3 52.5 13.4\n101 3.0 kg 52.5 13.4\n\
                    102 0.25 1 52.5 13.4\n103 7.0 1/m3 52.5 13.4\n";
        let out = parse_axis_position_value_text(text);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0], (100.0, 52.5, 13.4, 0.5, "kg/m3"));
        assert_eq!(out[1].4, "kg");
        assert_eq!(out[2].4, "1");
        assert_eq!(out[3].4, "1/m3");
    }
}
