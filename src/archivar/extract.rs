use super::*;

pub fn series_parse_bin(format: &str, bytes: &[u8]) -> Option<Vec<(f64, f64, u32)>> {
    if let Some(asset) = odf::OdfAsset::from_format(format) {
        return odf::odf_asset_series(asset, bytes).or_else(|| odf::parse_series(bytes));
    }
    if matches!(
        format,
        "cassini_tnf" | "maven_tnf" | "dart_tnf" | "messenger_tnf" | "gll_rss_tnf"
    ) {
        return odf::tnf_parse_series_raw(bytes).or_else(|| odf::tnf_parse_series(bytes));
    }
    match format {
        "rpw_efield" => crate::rpw::parse_series(bytes),
        "gsfc_ssi" => std::str::from_utf8(bytes)
            .ok()
            .and_then(gsfc_ssi::parse_series),
        "sorce_ascii" | "sorce_sim" => std::str::from_utf8(bytes)
            .ok()
            .and_then(sorce_ascii::parse_series),
        "timed_see_spwx" => std::str::from_utf8(bytes)
            .ok()
            .and_then(timed_see::parse_series),
        "imp8_mag_hr" => imp8_mag::parse_series(bytes),
        "helios_merged" => helios_merged::parse_series(bytes),
        "amanda_7yr" => amanda::parse_series(bytes),
        "sk_atm_bins" => sk_atm_bins::parse_series(bytes),
        "goes_xrs" => std::str::from_utf8(bytes).ok().and_then(goes::parse_tsv),
        "goes_sem" => goes_sem::parse_tsv(bytes),
        "intermagnet_dbdt" => intermagnet::parse_bin(bytes),
        "fixed_19_hist" => fixed_19_hist::parse_series(bytes),
        "wdc_minute" => wdc_minute::parse_series(bytes),
        "fixed_19_met" => fixed_19_met::parse_series(bytes),
        "omni2_serie" => omni2::parse_tsv(bytes),
        "omni2_serie_daily" => omni2::parse_tsv(bytes),
        "omni_hro" => omni_hro::parse_tsv(bytes),
        "mitdb" => mitdb::parse_bin(bytes),
        "circor" => phonocardiogram::parse_bin(bytes),
        "ltmm" => movement_monitoring::parse_bin(bytes),
        "llr" => llr::parse_series(bytes),
        "noaa_ccor" => ccor::parse_bin(bytes),
        "celestrak_eop" => celestrak_eop::parse_bin(bytes),
        "gk2a_ami" => gk2a_ami::parse_tsv(bytes).map(|granules| {
            granules
                .into_iter()
                .map(|g| (g.t, g.rad_mean as f64, gk2a_ami::COMP_RADIANCE))
                .collect()
        }),
        "goes_abi" => std::str::from_utf8(bytes)
            .ok()
            .and_then(goes_abi::parse_tsv)
            .map(|granules| {
                granules
                    .into_iter()
                    .map(|g| (g.t, g.rad_mean as f64, goes_abi::COMP_RADIANCE))
                    .collect()
            }),
        "atdf" => atdf::parse_series(bytes),
        "ulysses_atdf" => atdf::parse_uly_series(bytes),
        "ulysses_atdf_x" => atdf::parse_uly_series_x(bytes),
        "gll_rss_atdf" => atdf::parse_gll_series(bytes),
        "gll_rss_atdf_x" => atdf::parse_gll_series_x(bytes),
        "lro_trk" => lro_utf::parse_series(bytes),
        "himawari_hsd" => hsd::parse_series(bytes),
        "maxi" => crate::maxi::parse_bin(bytes).map(|curves| {
            let mut out = Vec::new();
            for c in curves {
                for s in c.samples {
                    out.push((s.t_tdb, s.flux as f64, c.band));
                }
            }
            out
        }),
        "voyager_saturn" => std::str::from_utf8(bytes)
            .ok()
            .and_then(voyager_saturn::parse_series),
        "mariner_occlt" => std::str::from_utf8(bytes)
            .ok()
            .and_then(mariner_occlt::parse_series),
        "cors_rinex" => cors::parse_series(bytes),
        "drs_fits" => drs_fits::parse_series(bytes),
        "demeter_isl" => demeter::parse_series(bytes),
        "masie_ice_extent" => std::str::from_utf8(bytes)
            .ok()
            .and_then(masie::parse_series),
        "kcdc_kascade" => kcdc::parse_series(bytes),
        "rosetta_odf" => ifms_agc::parse_series(bytes).map(|rows| {
            let mut out = Vec::with_capacity(rows.len() * 2);
            for (t, level, polar) in rows {
                out.push((t, level, ifms_agc::COMP_CARRIER_LEVEL));
                out.push((t, polar, ifms_agc::COMP_POLAR_ANGLE));
            }
            out
        }),
        "viking_text" => viking_text::parse_series(bytes),
        "voyager1_merged" => voyager_merged::parse_series(bytes),
        "voyager2_merged" => voyager_merged::parse_series(bytes),
        "odf_serie" => odf::odf_series(bytes),
        "ams02_spec" => tdat::ams02_series(bytes),
        "voyager_odr" => voyager_odr::parse_series(bytes),
        "voyager_occlt" => voyager_occlt::parse_series(bytes),
        "pds3_ring_occ" => pds3_ring_occ::parse_series(bytes),
        "pds3_fixed_width" => pds3_table::parse_table(bytes)
            .and_then(|t| fixed_width_rows_to_series(t.rows.iter().map(|r| r.values.as_slice()))),
        "pds3_binary" => pds3_binary::parse_table(bytes)
            .and_then(|t| fixed_width_rows_to_series(t.rows.iter().map(|r| r.values.as_slice()))),
        "pds3_img" => pds3_img::parse_series(bytes),
        "pds4_fixed_width" => pds4::parse_table(bytes)
            .and_then(|t| fixed_width_rows_to_series(t.rows.iter().map(|r| r.values.as_slice()))),
        "pds4_binary" => pds4_binary::parse_table(bytes)
            .and_then(|t| fixed_width_rows_to_series(t.rows.iter().map(|r| r.values.as_slice()))),
        "pds4_fits" => pds4_fits::parse_series(bytes),
        "pds4_img" => pds4_img::parse_series(bytes),
        "pradan_ch2" => pradan_ch2::parse_series(bytes),
        "hips_png" => hips::parse_asset(bytes),
        "hips3d" => hips3d::parse_asset(bytes),
        "gras_2c" => gras_2c::parse_series(bytes),
        "pds4_acs_nir" => acs_nir::parse_series(bytes),
        "iris" => iris::parse_series(bytes),
        "themis_asi" => themis_asi::parse_series(bytes),
        "themis_asi_timed_keogram" => themis_asi::parse_text(bytes),
        "themis_asi_fodg" => themis_asi::parse_fodg(bytes),
        "mariner_m10_edr" => mariner_m10_edr::parse_tsv(bytes),
        "mariner_rst" => mariner_rst::parse_raw(bytes),
        "mariner4_odg" => std::str::from_utf8(bytes)
            .ok()
            .and_then(mariner4_odg::parse_series),
        "bepicolombo_plasma" => bepicolombo::parse_series(bytes),
        "keogram" => keogram::parse_series(bytes),
        "galileo_odr" => galileo_odr::parse_series(bytes),
        "galileo_ionocal" => ionocal::parse_series(bytes),
        "cassini_rsr" => cassini_rsr::parse_series(bytes),
        "flac" => flac::parse_series(bytes),
        "bidsleep" => bidsleep::parse_series(bytes),
        "fits_velocity" => {
            let raw = if bytes.starts_with(&[0x1f, 0x8b]) {
                crate::archivar::inflate::gunzip(bytes)?
            } else {
                bytes.to_vec()
            };
            crate::fits_velocity::parse_series(&raw)
        }
        "las" => crate::las::las_series::parse_series(bytes),
        "hamqsl_solar" => hamqsl::parse_bin(bytes),
        "usgs_comcat_m45" => usgs_comcat::parse_tsv(bytes),
        "gwosc_events" => gwosc_events::parse_series(bytes),
        "usgs_geomag_efield" => usgs_geomag::parse_series(bytes),
        "quake_ptevent" => quake_event::parse_series(bytes),
        "mcon_event" => mcon_event::parse_series(bytes),
        "f107" => f107::parse_series(bytes),
        "mdi_polar" => std::str::from_utf8(bytes)
            .ok()
            .and_then(mdi_polar::parse_series),
        "kpvt_polar" => kpvt_polar::parse_series(bytes),
        "soho_eit_195" => soho_eit::parse_series(bytes),
        "soho_sem" => soho_sem::parse_series(bytes),
        "mwo_magnetogram" => mwo_magnetogram::parse_series(bytes),
        "goes_euvs" => euvs::parse_series(bytes),
        "euvi" => std::str::from_utf8(bytes).ok().and_then(euvi::parse_series),
        "aia" => aia::parse_series(bytes),
        "aia_cutout" => aia_cutout::parse_series(bytes),
        "hmi" => hmi::parse_tsv(bytes),
        "eve" => eve::parse_series(bytes),
        "hapi_csv" => std::str::from_utf8(bytes)
            .ok()
            .and_then(hapi_csv::parse_tsv),
        "kasi" => kasi::parse_series(bytes),
        "wqp_result" => wqp_result::parse_series(bytes),
        "fink" => fink::parse_series(bytes),
        "fink_cutout" => fink_cutout::parse_series(bytes),
        "jaxa_gpm_ku" => jaxa_gpm_ku::parse_series(bytes),
        "eea_noise" => eea_noise::parse_series(bytes),
        "gaia_rrl" => gaia_rrl::parse_series(bytes),
        "soho_lasco_cme" => soho_lasco::parse_series(bytes),
        "swpc_radio_bursts" => radio_burst::parse_series(bytes),
        "callisto" => callisto::parse_series(bytes),
        "wdc_ae" => wdc_ae::parse_series(bytes),
        "substorm" => substorm::parse_series(bytes),
        "bpa_gic" => bpa_gic::parse_series(bytes),
        "cdaweb_tec" => std::str::from_utf8(bytes)
            .ok()
            .and_then(cdaweb_tec::parse_series),
        "cdaweb_roti" => cdaweb_roti::parse_series(bytes),
        "impc_roti" => cdaweb_roti::parse_impc_series(bytes),
        "goes16_mag" => goes16_mag::parse_series(bytes),
        "poes19_meped" => poes19_meped::parse_series(bytes),
        "themis_mag" => themis_mag::parse_series(bytes),
        "carisma_mag" => carisma_mag::parse_series(bytes),
        "swarm_fac" => swarm_fac::parse_series(bytes),
        "superdarn_cpcp" => superdarn_cpcp::parse_series(bytes),
        "superdarn_cpcp_nc" => superdarn_cpcp::parse_series(bytes),
        "supermag_index" => supermag_index::parse_series(bytes),
        "swpc_efield" => swpc_efield::parse_tsv(bytes),
        "ssusi_aurora" => ssusi_aurora::parse_series(bytes),
        "ampere_fac" => ampere_fac::parse_series(bytes),
        "dmsp16_ssj" => dmsp16_ssj::parse_series(bytes),
        "dmsp17_ssj" => dmsp16_ssj::parse_series(bytes),
        "dmsp18_ssj" => dmsp16_ssj::parse_series(bytes),
        "pcn" => std::str::from_utf8(bytes).ok().and_then(pcn::parse_series),
        "oe417" => oe417::parse_series(bytes),
        "viking_grav" => std::str::from_utf8(bytes)
            .ok()
            .and_then(viking_grav::parse_series),
        "agrav" => std::str::from_utf8(bytes)
            .ok()
            .and_then(agrav::parse_series),
        "fermi_4lac" => fermi_4lac::parse_series(bytes),
        "fdsn_event" => fdsn_event::parse_series(bytes),
        "gfc" => gfc::parse_series(bytes),
        "emm_exi_l2a" => emm_exi::parse_series(bytes),
        "vlf_awesome" => vlf_awesome::parse_series(bytes),
        "ucar_fpi" => fpi_ucar::parse_series(bytes),
        "vnrd" => std::str::from_utf8(bytes).ok().and_then(vnrd::parse_series),
        _ => None,
    }
}

fn fixed_width_rows_to_series<'a, I>(rows: I) -> Option<Vec<(f64, f64, u32)>>
where
    I: IntoIterator<Item = &'a [Option<f64>]>,
{
    let mut out = Vec::new();
    for row in rows {
        let t = match row.first() {
            Some(Some(t)) => *t,
            _ => continue,
        };
        for (j, v) in row.iter().enumerate().skip(1) {
            if let Some(x) = v {
                out.push((t, *x, j as u32));
            }
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

pub fn verify_records(format: &str, bytes: &[u8]) -> Option<usize> {
    match format {
        "catalog_mpcorb" => {
            let (chunks, _) = bytes.as_chunks::<{ crate::mpcorb::RECORD_STRIDE }>();
            Some(
                chunks
                    .iter()
                    .filter(|c| crate::mpcorb::parse_record(*c).is_some())
                    .count(),
            )
        }
        "catalog_dcom5" => {
            let (chunks, _) = bytes.as_chunks::<{ crate::dastcom::COMET_RECORD_BYTES }>();
            Some(
                chunks
                    .iter()
                    .filter(|c| crate::dastcom::parse_comet_record(*c).is_some())
                    .count(),
            )
        }
        "catalog_des_y6" => Some(
            std::str::from_utf8(bytes)
                .ok()
                .map(|text| crate::des_y6::parse_catalog_tsv(text).len())?,
        ),
        "catalog_ossos" => {
            let (chunks, _) = bytes.as_chunks::<{ crate::ossos::OSSOS_RECORD_STRIDE }>();
            Some(
                chunks
                    .iter()
                    .filter(|c| crate::ossos::parse_record(*c).is_some())
                    .count(),
            )
        }
        "catalog_gaia_sso" => {
            let lsk = crate::archivar::embedded_lsk()?;
            let text = std::str::from_utf8(bytes).ok()?;
            crate::gaia_sso::parse_observation_csv(text, &lsk).map(|(bodies, _)| bodies.len())
        }
        "blinkverse" | "blinkverse_frb" => blinkverse::parse_bin(bytes).map(|t| t.rows.len()),
        "lamost_dr10" => lamost::parse_tsv(bytes).map(|t| t.rows.len()),
        "alerce_ztf" => alerce_ztf::parse_json(bytes).map(|t| t.rows.len()),
        "heasarc_w3browse" => heasarc_w3browse::parse_bin(bytes).map(|t| t.rows.len()),
        "osc_transients" => osc::parse_json(bytes).map(|t| t.rows.len()),
        "zcta_gazetteer" => crate::archivar::zcta::parse_bin(bytes).map(|rows| rows.len()),
        "openmadrigal" => openmadrigal::parse_isprint(bytes).map(|print| print.rows.len()),
        "mpcobs" => {
            if !bytes.len().is_multiple_of(MPCOBS_RECORD_STRIDE) {
                return None;
            }
            let mut n = 0usize;
            for c in bytes.as_chunks::<MPCOBS_RECORD_STRIDE>().0 {
                let epoch = f64::from_le_bytes(c[0..8].try_into().ok()?);
                let ra = f64::from_le_bytes(c[8..16].try_into().ok()?);
                let dec = f64::from_le_bytes(c[16..24].try_into().ok()?);
                if epoch.is_finite() && ra.is_finite() && dec.is_finite() {
                    n += 1;
                }
            }
            Some(n)
        }
        "apdb" => {
            if bytes.is_empty() {
                return None;
            }
            Some(
                String::from_utf8_lossy(bytes)
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .count(),
            )
        }
        "solar_system_bodies" => {
            if bytes.len() < 8 || bytes[0..4] != SOLAR_BODIES_MAGIC {
                return None;
            }
            let n = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
            let stride = 64 + 64 + 8 + 8 + 11 * 8;
            if bytes.len() != 8 + n * stride {
                return None;
            }
            Some(n)
        }
        "aia_cutout" => aia_cutout::parse_bin(bytes).map(|rows| rows.len()),
        "hips_png" => hips::parse_asset(bytes).map(|_| 1),
        "hips3d" => hips3d::parse_bin(bytes).map(|m| m.tiles.len()),
        "wallaby_pdr2" => wallaby::parse_tsv(bytes).map(|rows| rows.len()),
        "tar_zst" => tar_zst::parse_bin(bytes).map(|members| members.len()),
        "astrometry_series" => astrometry_series_counts(bytes).map(|(_, samples)| samples),
        "nsdb" => nsdb::parse_bin(bytes).map(|obs| obs.len()),
        "viking_grav" => std::str::from_utf8(bytes)
            .ok()
            .and_then(viking_grav::parse_tsv)
            .map(|rows| rows.len()),
        _ => None,
    }
}

pub fn astrometry_series_counts(bytes: &[u8]) -> Option<(usize, usize)> {
    let series = astrometry_series::parse_bin(bytes)?;
    let samples: usize = series.iter().map(|s| s.samples.len()).sum();
    Some((series.len(), samples))
}

const MPCOBS_RECORD_STRIDE: usize = 50;
const SOLAR_BODIES_MAGIC: [u8; 4] = [0xCF, 0x86, 0x0A, 0x00];

pub fn phase_series_parse_bin(format: &str, bytes: &[u8]) -> Option<Vec<odf::TnfPhaseRow>> {
    if matches!(
        format,
        "cassini_tnf" | "maven_tnf" | "dart_tnf" | "messenger_tnf" | "gll_rss_tnf"
    ) {
        return odf::tnf_phase_series_raw(bytes).or_else(|| odf::tnf_phase_series(bytes));
    }
    match format {
        "eht_uvfits" => uvfits::beat_rows(bytes),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SeriesRow {
    pub t: f64,
    pub value: f64,
    pub comp: u32,
    pub freq: f64,
    pub bin_width: f64,
}

pub fn series_rows(format: &str, bytes: &[u8]) -> Option<Vec<SeriesRow>> {
    if let Some(rows) = phase_series_parse_bin(format, bytes) {
        return Some(
            rows.into_iter()
                .map(|r| SeriesRow {
                    t: r.t,
                    value: r.value,
                    comp: r.comp,
                    freq: r.freq,
                    bin_width: r.bin_width,
                })
                .collect(),
        );
    }
    series_parse_bin(format, bytes).map(|recs| {
        let (freq, bin_width) = (spectral::SPECTRAL_NO_BAND, spectral::SPECTRAL_NO_BAND);
        recs.into_iter()
            .map(|(t, value, comp)| SeriesRow {
                t,
                value,
                comp,
                freq,
                bin_width,
            })
            .collect()
    })
}

#[derive(Clone, Debug)]
pub struct NamedSeries {
    pub rows: Vec<SeriesRow>,
    pub names: Vec<String>,
}

pub fn series_named(format: &str, bytes: &[u8]) -> Option<NamedSeries> {
    if format == "dsn_snapshot" {
        let (rows, names) = dsn::series_parse(bytes)?;
        let (freq, bin_width) = (spectral::SPECTRAL_NO_BAND, spectral::SPECTRAL_NO_BAND);
        return Some(NamedSeries {
            rows: rows
                .into_iter()
                .map(|(t, value, comp)| SeriesRow {
                    t,
                    value,
                    comp,
                    freq,
                    bin_width,
                })
                .collect(),
            names,
        });
    }
    let (names, raw_rows) = match format {
        "pds3_fixed_width" => {
            let table = pds3_table::parse_table(bytes)?;
            let names: Vec<String> = table.columns.into_iter().map(|c| c.name).collect();
            let rows = fixed_width_rows_to_series(table.rows.iter().map(|r| r.values.as_slice()))?;
            (names, rows)
        }
        "pds3_binary" => {
            let table = pds3_binary::parse_table(bytes)?;
            let names: Vec<String> = table.columns.into_iter().map(|c| c.name).collect();
            let rows = fixed_width_rows_to_series(table.rows.iter().map(|r| r.values.as_slice()))?;
            (names, rows)
        }
        "pds3_img" => {
            let raster = pds3_img::parse_image(bytes)?;
            let names: Vec<String> = raster.band_names.clone();
            let rows = pds3_img::band_means(&raster)?;
            (names, rows)
        }
        "pds4_fixed_width" => {
            let table = pds4::parse_table(bytes)?;
            let names: Vec<String> = table.columns.into_iter().map(|c| c.name).collect();
            let rows = fixed_width_rows_to_series(table.rows.iter().map(|r| r.values.as_slice()))?;
            (names, rows)
        }
        "pds4_binary" => {
            let table = pds4_binary::parse_table(bytes)?;
            let names: Vec<String> = table.columns.into_iter().map(|c| c.name).collect();
            let rows = fixed_width_rows_to_series(table.rows.iter().map(|r| r.values.as_slice()))?;
            (names, rows)
        }
        "pds4_fits" => {
            let (names, rows) = pds4_fits::parse_named_series(bytes)?;
            (names, rows)
        }
        "pds4_img" => {
            let rows = pds4_img::parse_series(bytes)?;
            let names: Vec<String> = (0..pds4_img::LINE_COUNT as u32)
                .map(pds4_img::component_name)
                .collect();
            (names, rows)
        }
        "pds3_ring_occ" => {
            let rows = pds3_ring_occ::parse_series_table(bytes)?;
            let names: Vec<String> = [pds3_ring_occ::COMP_SIGNAL_RE, pds3_ring_occ::COMP_SIGNAL_IM]
                .into_iter()
                .filter_map(|comp| series_component_name("pds3_ring_occ", comp).map(str::to_string))
                .collect();
            (names, rows)
        }
        "fink_cutout" => {
            let rows = fink_cutout::parse_series(bytes)?;
            let name = fink_cutout::component_name(fink_cutout::COMP_FLUX)?.to_string();
            (vec![name], rows)
        }
        "aia_cutout" => {
            let rows = aia_cutout::parse_series(bytes)?;
            let names: Vec<String> = (0..aia_cutout::BANDS.len() as u32)
                .filter_map(|comp| aia_cutout::component_name(comp).map(str::to_string))
                .collect();
            (names, rows)
        }
        "jaxa_gpm_ku" => {
            let rows = jaxa_gpm_ku::parse_series(bytes)?;
            let name = jaxa_gpm_ku::component_name(jaxa_gpm_ku::COMP_ECHO_POWER)?.to_string();
            (vec![name], rows)
        }
        "imp8_mag_hr" => (imp8_mag::names(), imp8_mag::parse_series(bytes)?),
        "gwosc_events" => (gwosc_events::names(), gwosc_events::parse_series(bytes)?),
        "helios_merged" => (helios_merged::names(), helios_merged::parse_series(bytes)?),
        "sk_atm_bins" => (sk_atm_bins::names(), sk_atm_bins::parse_series(bytes)?),
        "gras_2c" => {
            let recs = gras_2c::parse_series(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp).map(gras_2c::gate_name).collect();
            (names, recs)
        }
        "pds4_acs_nir" => {
            let recs = acs_nir::parse_series(bytes)?;
            let names: Vec<String> = (0..acs_nir::ROW_DATA_COUNT as u32)
                .map(acs_nir::component_name)
                .collect();
            (names, recs)
        }
        "iris" => {
            let recs = iris::parse_series(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp).map(iris::component_name).collect();
            (names, recs)
        }
        "bepicolombo_plasma" => {
            let recs = bepicolombo::parse_series(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp).map(bepicolombo::component_name).collect();
            (names, recs)
        }
        "themis_asi" => {
            let recs = themis_asi::parse_series(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp).map(themis_asi::component_name).collect();
            (names, recs)
        }
        "themis_asi_timed_keogram" => {
            let recs = themis_asi::parse_text(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp)
                .map(themis_asi::tkdg_component_name)
                .collect();
            (names, recs)
        }
        "themis_asi_fodg" => {
            let recs = themis_asi::parse_fodg(bytes)?;
            let max_comp = recs.iter().map(|r| r.2).max()?;
            let names: Vec<String> = (0..=max_comp)
                .map(themis_asi::fodg_component_name)
                .collect();
            (names, recs)
        }
        "keogram" => {
            let recs = keogram::parse_csv(bytes)?;
            let mut names: Vec<String> = Vec::new();
            let mut rows: Vec<(f64, f64, u32)> = Vec::with_capacity(recs.len());
            for (t, comp, mean) in recs {
                let idx = comp as usize;
                if idx >= names.len() {
                    names.resize_with(idx + 1, String::new);
                }
                names[idx] = keogram::component_name(comp);
                rows.push((t, mean, comp));
            }
            (names, rows)
        }
        _ => return None,
    };
    let (freq, bin_width) = (spectral::SPECTRAL_NO_BAND, spectral::SPECTRAL_NO_BAND);
    Some(NamedSeries {
        rows: raw_rows
            .into_iter()
            .map(|(t, value, comp)| SeriesRow {
                t,
                value,
                comp,
                freq,
                bin_width,
            })
            .collect(),
        names,
    })
}

pub fn series_declared_fields(format: &str, names: &[String], tau: f64) -> Vec<FieldConfig> {
    match format {
        "gras_2c" => names
            .iter()
            .enumerate()
            .filter_map(|(comp, _)| gras_2c::gate_field(comp as u32, tau))
            .collect(),
        "kasi" => kasi::declared_fields(tau),
        "wqp_result" => wqp_result::declared_fields(tau),
        "fink" => fink::declared_fields(tau),
        "fink_cutout" => fink_cutout::declared_fields(tau),
        "aia_cutout" => aia_cutout::declared_fields(tau),
        "jaxa_gpm_ku" => jaxa_gpm_ku::declared_fields(tau),
        "eea_noise" => eea_noise::declared_fields(tau),
        "gaia_rrl" => gaia_rrl::declared_fields(tau),
        "gwosc_events" => gwosc_events::declared_fields(tau),
        "soho_lasco_cme" => soho_lasco::declared_fields(tau),
        "swpc_radio_bursts" => radio_burst::declared_fields(tau),
        "callisto" => callisto::declared_fields(tau),
        "wdc_ae" => wdc_ae::declared_fields(tau),
        "substorm" => substorm::declared_fields(tau),
        "bpa_gic" => bpa_gic::declared_fields(tau),
        "cdaweb_tec" => cdaweb_tec::declared_fields(tau),
        "cdaweb_roti" => cdaweb_roti::declared_fields(tau),
        "impc_roti" => cdaweb_roti::impc_roti_declared_fields(tau),
        "goes16_mag" => goes16_mag::declared_fields(tau),
        "goes_sem" => goes_sem::declared_fields(tau),
        "poes19_meped" => poes19_meped::declared_fields(tau),
        "themis_mag" => themis_mag::declared_fields(tau),
        "carisma_mag" => carisma_mag::declared_fields(tau),
        "mcon_event" => mcon_event::declared_fields(tau),
        "swarm_fac" => swarm_fac::declared_fields(tau),
        "superdarn_cpcp" => superdarn_cpcp::declared_fields(tau),
        "superdarn_cpcp_nc" => superdarn_cpcp::declared_fields(tau),
        "supermag_index" => supermag_index::declared_fields(tau),
        "swpc_efield" => swpc_efield::declared_fields(tau),
        "usgs_geomag_efield" => usgs_geomag::declared_fields(tau),
        "ssusi_aurora" => ssusi_aurora::declared_fields(tau),
        "ampere_fac" => ampere_fac::declared_fields(tau),
        "dmsp16_ssj" => dmsp16_ssj::declared_fields(tau),
        "dmsp17_ssj" => dmsp16_ssj::declared_fields_for("dmsp17_ssj", tau),
        "dmsp18_ssj" => dmsp16_ssj::declared_fields_for("dmsp18_ssj", tau),
        "pcn" => pcn::declared_fields(tau),
        "viking_grav" => viking_grav::declared_fields(tau),
        "agrav" => agrav::declared_fields(tau),
        "fermi_4lac" => fermi_4lac::declared_fields(tau),
        "fdsn_event" => fdsn_event::declared_fields(tau),
        "gfc" => gfc::declared_fields(tau),
        "vlf_awesome" => vlf_awesome::declared_fields(tau),
        "pds4_acs_nir" => acs_nir::declared_fields(),
        "themis_asi" => themis_asi::declared_fields(names, tau),
        "themis_asi_timed_keogram" => themis_asi::tkdg_declared_fields(names, tau),
        "themis_asi_fodg" => themis_asi::fodg_declared_fields(names, tau),
        "iris" => iris::declared_fields(names, tau),
        "keogram" => keogram::declared_fields(names, tau),
        _ => Vec::new(),
    }
}

pub fn sample_phase(channel: &Channel, sensor: &FieldConfig) -> Option<f64> {
    if sensor.key != "ul_phase_cycles" {
        return None;
    }
    odf::carrier_phase_rad(channel.value)
}

pub fn series_component_name(format: &str, comp: u32) -> Option<&'static str> {
    match format {
        "rpw_efield" => match comp {
            crate::rpw::COMP_EY => Some("rpw_e_y"),
            crate::rpw::COMP_EZ => Some("rpw_e_z"),
            _ => None,
        },
        "gsfc_ssi" => gsfc_ssi::component_name(comp),
        "sorce_ascii" | "sorce_sim" => sorce_ascii::component_name(comp),
        "timed_see_spwx" => timed_see::component_name(comp),
        "imp8_mag_hr" => imp8_mag::component_name(comp),
        "gwosc_events" => gwosc_events::component_name(comp),
        "helios_merged" => helios_merged::component_name(comp),
        "amanda_7yr" => amanda::component_name(comp),
        "sk_atm_bins" => sk_atm_bins::component_name(comp),
        "ucar_fpi" => match comp {
            fpi_ucar::COMP_MERID => Some("fpi_mer_wind_ms"),
            fpi_ucar::COMP_ZONAL => Some("fpi_zon_wind_ms"),
            _ => None,
        },
        "goes_xrs" => match comp {
            goes::COMP_XRSA => Some("goes_xrs_xrsa"),
            goes::COMP_XRSB => Some("goes_xrs_xrsb"),
            _ => None,
        },
        "goes_sem" => goes_sem::component_name(comp),
        "intermagnet_dbdt" => match comp {
            intermagnet::COMP_DBDT => Some("intermagnet_dbdt"),
            _ => None,
        },
        "omni2_serie" => match comp {
            omni2::COMP_V1800 => Some("omni_solarwind_flow_speed_kms"),
            omni2::COMP_N1800 => Some("omni_solarwind_density_percc"),
            omni2::COMP_T1800 => Some("omni_solarwind_temp_k"),
            omni2::COMP_BX => Some("omni_imf_bx_gse_nt"),
            omni2::COMP_BY => Some("omni_imf_by_gsm_nt"),
            omni2::COMP_BZ => Some("omni_imf_bz_gsm_nt"),
            omni2::COMP_PRESSURE => Some("omni_solarwind_pressure_npa"),
            omni2::COMP_AE => Some("magnetosphere_ae_nt"),
            omni2::COMP_AL => Some("magnetosphere_al_nt"),
            omni2::COMP_AU => Some("magnetosphere_au_nt"),
            omni2::COMP_SYMH => Some("magnetosphere_symh_nt"),
            omni2::COMP_DST => Some("magnetosphere_dst_nt"),
            _ => None,
        },
        "omni2_serie_daily" => match comp {
            omni2::COMP_V1800 => Some("omni_solarwind_flow_speed_kms_daily"),
            omni2::COMP_N1800 => Some("omni_solarwind_density_percc_daily"),
            omni2::COMP_T1800 => Some("omni_solarwind_temp_k_daily"),
            omni2::COMP_BX => Some("omni_imf_bx_gse_nt_daily"),
            omni2::COMP_BY => Some("omni_imf_by_gsm_nt_daily"),
            omni2::COMP_BZ => Some("omni_imf_bz_gsm_nt_daily"),
            omni2::COMP_PRESSURE => Some("omni_solarwind_pressure_npa_daily"),
            omni2::COMP_AE => Some("magnetosphere_ae_nt_daily"),
            omni2::COMP_AL => Some("magnetosphere_al_nt_daily"),
            omni2::COMP_AU => Some("magnetosphere_au_nt_daily"),
            omni2::COMP_SYMH => Some("magnetosphere_symh_nt_daily"),
            omni2::COMP_DST => Some("magnetosphere_dst_nt_daily"),
            _ => None,
        },
        "omni_hro" => match comp {
            omni_hro::COMP_IMF_F => Some("omni_hro_imf_f_nt"),
            omni_hro::COMP_IMF_BX_GSE => Some("omni_hro_imf_bx_gse_nt"),
            omni_hro::COMP_IMF_BY_GSM => Some("omni_hro_imf_by_gsm_nt"),
            omni_hro::COMP_IMF_BZ_GSM => Some("omni_hro_imf_bz_gsm_nt"),
            omni_hro::COMP_SW_FLOW_SPEED => Some("omni_hro_solarwind_flow_speed_kms"),
            omni_hro::COMP_SW_DENSITY => Some("omni_hro_solarwind_density_percc"),
            omni_hro::COMP_SW_TEMP => Some("omni_hro_solarwind_temp_k"),
            omni_hro::COMP_SW_PRESSURE => Some("omni_hro_solarwind_pressure_npa"),
            _ => None,
        },
        "hamqsl_solar" => match comp {
            hamqsl::COMP_SOLARFLUX => Some("hamqsl_solarflux_sfu"),
            hamqsl::COMP_SOLARWIND => Some("hamqsl_solarwind_kms"),
            hamqsl::COMP_MAGFIELD => Some("hamqsl_magneticfield_nt"),
            _ => None,
        },
        "usgs_comcat_m45" => usgs_comcat::component_name(comp),
        "quake_ptevent" => quake_event::component_name(comp),
        "f107" => f107::component_name(comp),
        "mdi_polar" => mdi_polar::component_name(comp),
        "kpvt_polar" => kpvt_polar::component_name(comp),
        "soho_eit_195" => soho_eit::component_name(comp),
        "soho_sem" => soho_sem::component_name(comp),
        "mwo_magnetogram" => mwo_magnetogram::component_name(comp),
        "goes_euvs" => euvs::component_name(comp),
        "euvi" => euvi::component_name(comp),
        "mitdb" => match comp {
            mitdb::COMP_MLII => Some("mitdb_mlii"),
            mitdb::COMP_V1 => Some("mitdb_v1"),
            mitdb::COMP_V2 => Some("mitdb_v2"),
            mitdb::COMP_V4 => Some("mitdb_v4"),
            mitdb::COMP_V5 => Some("mitdb_v5"),
            _ => None,
        },
        "circor" => match comp {
            phonocardiogram::COMP_AV => Some("circor_pcg_av"),
            phonocardiogram::COMP_MV => Some("circor_pcg_mv"),
            phonocardiogram::COMP_PV => Some("circor_pcg_pv"),
            phonocardiogram::COMP_TV => Some("circor_pcg_tv"),
            phonocardiogram::COMP_PHC => Some("circor_pcg_phc"),
            _ => None,
        },
        "ltmm" => match comp {
            movement_monitoring::COMP_V => Some("ltmm_v_accel"),
            movement_monitoring::COMP_ML => Some("ltmm_ml_accel"),
            movement_monitoring::COMP_AP => Some("ltmm_ap_accel"),
            movement_monitoring::COMP_YAW => Some("ltmm_yaw_rate"),
            movement_monitoring::COMP_PITCH => Some("ltmm_pitch_rate"),
            movement_monitoring::COMP_ROLL => Some("ltmm_roll_rate"),
            _ => None,
        },
        "noaa_ccor" => match comp {
            ccor::COMP_INTENSITY => Some("noaa_ccor_intensity_dn"),
            _ => None,
        },
        "aia" => match comp {
            aia::COMP_94 => Some("aia_94_dn"),
            aia::COMP_131 => Some("aia_131_dn"),
            aia::COMP_171 => Some("aia_171_dn"),
            aia::COMP_193 => Some("aia_193_dn"),
            aia::COMP_211 => Some("aia_211_dn"),
            aia::COMP_304 => Some("aia_304_dn"),
            aia::COMP_335 => Some("aia_335_dn"),
            _ => None,
        },
        "hmi" => match comp {
            hmi::COMP_FRONT | hmi::COMP_SIDE | hmi::COMP_COMBINED => Some("hmi_m_720s_blos"),
            _ => None,
        },
        "eve" => match comp {
            eve::COMP_94 => Some("eve_94_line_irradiance"),
            eve::COMP_131 => Some("eve_131_line_irradiance"),
            eve::COMP_171 => Some("eve_171_line_irradiance"),
            eve::COMP_195 => Some("eve_195_line_irradiance"),
            eve::COMP_211 => Some("eve_211_line_irradiance"),
            eve::COMP_284 => Some("eve_284_line_irradiance"),
            eve::COMP_304 => Some("eve_304_line_irradiance"),
            eve::COMP_335 => Some("eve_335_line_irradiance"),
            eve::COMP_584 => Some("eve_584_line_irradiance"),
            eve::COMP_977 => Some("eve_977_line_irradiance"),
            eve::COMP_1032 => Some("eve_1032_line_irradiance"),
            _ => None,
        },
        "hapi_csv" => match comp {
            1 => Some("hapi_csv_magnitude_nt"),
            2 => Some("hapi_csv_x_nt"),
            3 => Some("hapi_csv_y_nt"),
            4 => Some("hapi_csv_z_nt"),
            _ => None,
        },
        "celestrak_eop" => match comp {
            celestrak_eop::COMP_UT1_UTC => Some("eop_iers_ut1_utc_s"),
            celestrak_eop::COMP_PMX => Some("eop_iers_polar_motion_x_arcsec"),
            celestrak_eop::COMP_PMY => Some("eop_iers_polar_motion_y_arcsec"),
            celestrak_eop::COMP_LOD => Some("eop_iers_lod_s"),
            _ => None,
        },
        "gk2a_ami" => gk2a_ami::component_name(comp),
        "hips_png" => hips::component_name(comp),
        "hips3d" => hips3d::component_name(comp),
        "goes_abi" => goes_abi::component_name(comp),
        "mtg_li" => mtg_li::component_name(comp),
        "emm_exi_l2a" => emm_exi::component_name(comp),
        "atdf" => atdf::component_name(comp),
        "ulysses_atdf" => atdf::uly_component_name(comp),
        "ulysses_atdf_x" => atdf::uly_component_name(comp),
        "gll_rss_atdf" => atdf::gll_component_name(comp),
        "gll_rss_atdf_x" => atdf::gll_component_name(comp),
        "lro_trk" => lro_utf::component_name(comp),
        "himawari_hsd" => hsd::component_name(comp),
        "maxi" => match comp {
            crate::maxi::BAND_2_20 => Some("maxi_2_20kev_flux_ph_s_cm2"),
            crate::maxi::BAND_2_4 => Some("maxi_2_4kev_flux_ph_s_cm2"),
            crate::maxi::BAND_4_10 => Some("maxi_4_10kev_flux_ph_s_cm2"),
            crate::maxi::BAND_10_20 => Some("maxi_10_20kev_flux_ph_s_cm2"),
            _ => None,
        },
        "voyager_saturn" => match comp {
            voyager_saturn::COMP_DOPPLER_HP => Some("voyager_saturn_doppler_count_hp"),
            voyager_saturn::COMP_DOPPLER_LP => Some("voyager_saturn_doppler_count_lp"),
            voyager_saturn::COMP_ANGLE_A => Some("voyager_saturn_angle_a"),
            voyager_saturn::COMP_ANGLE_B => Some("voyager_saturn_angle_b"),
            _ => None,
        },
        "mariner_occlt" => match comp {
            mariner_occlt::COMP_AMP_MIN => Some("mariner10_occlt_amp_min"),
            mariner_occlt::COMP_AMP_MAX => Some("mariner10_occlt_amp_max"),
            mariner_occlt::COMP_AMP_MEAN => Some("mariner10_occlt_amp_mean"),
            mariner_occlt::COMP_AMP_STD => Some("mariner10_occlt_amp_std"),
            _ => None,
        },
        "voyager_occlt" => match comp {
            voyager_occlt::COMP_AMP_MIN => Some("voyager_occlt_amp_min"),
            voyager_occlt::COMP_AMP_MAX => Some("voyager_occlt_amp_max"),
            voyager_occlt::COMP_AMP_MEAN => Some("voyager_occlt_amp_mean"),
            _ => None,
        },
        "cors_rinex" => match comp {
            cors::OBS_L1 => Some("cors_rinex_l1_cycle"),
            cors::OBS_L2 => Some("cors_rinex_l2_cycle"),
            cors::OBS_L5 => Some("cors_rinex_l5_cycle"),
            cors::OBS_C1 => Some("cors_rinex_c1_m"),
            cors::OBS_P1 => Some("cors_rinex_p1_m"),
            cors::OBS_C2 => Some("cors_rinex_c2_m"),
            cors::OBS_P2 => Some("cors_rinex_p2_m"),
            cors::OBS_C5 => Some("cors_rinex_c5_m"),
            cors::OBS_S1 => Some("cors_rinex_s1_dbhz"),
            cors::OBS_S2 => Some("cors_rinex_s2_dbhz"),
            cors::OBS_S5 => Some("cors_rinex_s5_dbhz"),
            _ => None,
        },
        "drs_fits" => match comp {
            drs_fits::COMP_GX => Some("lpf_drs_dg_x_ms2"),
            drs_fits::COMP_GY => Some("lpf_drs_dg_y_ms2"),
            drs_fits::COMP_GZ => Some("lpf_drs_dg_z_ms2"),
            _ => None,
        },
        "pradan_ch2" => pradan_ch2::component_name(comp),
        "demeter_isl" => match comp {
            demeter::COMP_ORBIT => Some("demeter_isl_orbit_count"),
            demeter::COMP_NE => Some("demeter_isl_ne_cm3"),
            demeter::COMP_NI => Some("demeter_isl_ni_cm3"),
            demeter::COMP_TE => Some("demeter_isl_te_k"),
            demeter::COMP_VF => Some("demeter_isl_vf_v"),
            demeter::COMP_VI0 => Some("demeter_isl_vi0_ms"),
            _ => None,
        },
        "kcdc_kascade" => match comp {
            kcdc::COMP_ARRAY_E => Some("kcdc_kascade_energy_ev"),
            kcdc::COMP_ARRAY_XC => Some("kcdc_kascade_x_core_m"),
            kcdc::COMP_ARRAY_YC => Some("kcdc_kascade_y_core_m"),
            kcdc::COMP_ARRAY_ZE => Some("kcdc_kascade_zenith_deg"),
            kcdc::COMP_ARRAY_AZ => Some("kcdc_kascade_azimuth_deg"),
            kcdc::COMP_ARRAY_NE => Some("kcdc_kascade_ne_count"),
            kcdc::COMP_ARRAY_NMU => Some("kcdc_kascade_nmu_count"),
            kcdc::COMP_ARRAY_AGE => Some("kcdc_kascade_shower_age"),
            kcdc::COMP_CALO_NHAD => Some("kcdc_calorimeter_nhad_count"),
            kcdc::COMP_CALO_EHAD => Some("kcdc_calorimeter_ehad_ev"),
            kcdc::COMP_GRANDE_XC => Some("kcdc_grande_x_core_m"),
            kcdc::COMP_GRANDE_YC => Some("kcdc_grande_y_core_m"),
            kcdc::COMP_GRANDE_ZE => Some("kcdc_grande_zenith_deg"),
            kcdc::COMP_GRANDE_AZ => Some("kcdc_grande_azimuth_deg"),
            kcdc::COMP_GRANDE_NCH => Some("kcdc_grande_nch_count"),
            kcdc::COMP_GRANDE_NMU => Some("kcdc_grande_nmu_count"),
            kcdc::COMP_GRANDE_AGE => Some("kcdc_grande_shower_age"),
            kcdc::COMP_GEN_T => Some("kcdc_general_air_temp_c"),
            kcdc::COMP_GEN_P => Some("kcdc_general_air_pressure_hpa"),
            kcdc::COMP_LOPES_EFIELDMAX => Some("kcdc_lopes_efieldmax_v_m"),
            _ => None,
        },
        "juno_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("juno_odf_observable_hz"),
            _ => None,
        },
        "juno_ocru_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("juno_ocru_odf_observable_hz"),
            _ => None,
        },
        "magellan_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("magellan_odf_observable_hz"),
            _ => None,
        },
        "mgs_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("mgs_odf_observable_hz"),
            _ => None,
        },
        "mro_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("mro_odf_observable_hz"),
            _ => None,
        },
        "odyssey_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("odyssey_odf_observable_hz"),
            _ => None,
        },
        "messenger_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("messenger_odf_observable_hz"),
            _ => None,
        },
        "mars_express_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("mars_express_odf_observable_hz"),
            _ => None,
        },
        "llr" => llr::component_name(comp),
        "rosetta_odf" => match comp {
            ifms_agc::COMP_CARRIER_LEVEL => Some("rosetta_odf_carrier_level_dbm"),
            ifms_agc::COMP_POLAR_ANGLE => Some("rosetta_odf_polar_angle_cycles"),
            _ => None,
        },
        "viking_text" => match comp {
            viking_text::COMP_RANGE_KM => Some("viking_lander_range_km"),
            viking_text::COMP_RANGE_RATE_KM_S => Some("viking_lander_range_rate_km_s"),
            _ => None,
        },
        "voyager2_merged" => match comp {
            voyager_merged::COMP_B_NT => Some("voyager2_b_nt"),
            voyager_merged::COMP_SPEED_KM_S => Some("voyager2_speed_km_s"),
            voyager_merged::COMP_DENSITY_N_CC => Some("voyager2_density_n_cc"),
            voyager_merged::COMP_TEMP_K => Some("voyager2_temp_k"),
            voyager_merged::COMP_DISTANCE_AU => Some("voyager2_distance_au"),
            voyager_merged::COMP_HGI_LAT_DEG => Some("voyager2_hgi_lat_deg"),
            voyager_merged::COMP_HGI_LON_DEG => Some("voyager2_hgi_lon_deg"),
            voyager_merged::COMP_FLUX_1 => Some("voyager2_flux_0_52_1_45_mev"),
            voyager_merged::COMP_FLUX_2 => Some("voyager2_flux_3_04_17_3_mev"),
            voyager_merged::COMP_FLUX_3 => Some("voyager2_flux_22_0_30_0_mev"),
            voyager_merged::COMP_FLUX_4 => Some("voyager2_flux_3_000_4_600_mev"),
            voyager_merged::COMP_FLUX_5 => Some("voyager2_flux_4_600_6_200_mev"),
            voyager_merged::COMP_FLUX_6 => Some("voyager2_flux_6_200_7_700_mev"),
            voyager_merged::COMP_FLUX_7 => Some("voyager2_flux_7_700_12_800_mev"),
            voyager_merged::COMP_FLUX_8 => Some("voyager2_flux_12_800_17_900_mev"),
            voyager_merged::COMP_FLUX_9 => Some("voyager2_flux_17_900_30_000_mev"),
            voyager_merged::COMP_FLUX_10 => Some("voyager2_flux_30_000_48_000_mev"),
            voyager_merged::COMP_FLUX_11 => Some("voyager2_flux_48_000_56_000_mev"),
            voyager_merged::COMP_FLUX_12 => Some("voyager2_flux_75_861_82_562_mev"),
            voyager_merged::COMP_FLUX_13 => Some("voyager2_flux_130_339_154_217_mev"),
            voyager_merged::COMP_FLUX_14 => Some("voyager2_flux_154_217_171_338_mev"),
            voyager_merged::COMP_FLUX_15 => Some("voyager2_flux_171_338_193_643_mev"),
            voyager_merged::COMP_FLUX_16 => Some("voyager2_flux_193_643_208_152_mev"),
            voyager_merged::COMP_FLUX_17 => Some("voyager2_flux_208_152_245_690_mev"),
            voyager_merged::COMP_FLUX_18 => Some("voyager2_flux_245_690_272_300_mev"),
            voyager_merged::COMP_FLUX_19 => Some("voyager2_flux_272_300_344_010_mev"),
            voyager_merged::COMP_FLUX_20 => Some("voyager2_flux_344_010_478_623_mev"),
            voyager_merged::COMP_FLUX_21 => Some("voyager2_flux_478_623_598_667_mev"),
            voyager_merged::COMP_B_VECTOR_NT => Some("voyager2_b_vector_nt"),
            voyager_merged::COMP_BR_RTN_NT => Some("voyager2_br_rtn_nt"),
            voyager_merged::COMP_BT_RTN_NT => Some("voyager2_bt_rtn_nt"),
            voyager_merged::COMP_BN_RTN_NT => Some("voyager2_bn_rtn_nt"),
            voyager_merged::COMP_FLOW_THETA_DEG => Some("voyager2_flow_theta_deg"),
            voyager_merged::COMP_FLOW_PHI_DEG => Some("voyager2_flow_phi_deg"),
            _ => None,
        },
        "voyager1_merged" => match comp {
            voyager_merged::COMP_B_NT => Some("voyager1_b_nt"),
            voyager_merged::COMP_SPEED_KM_S => Some("voyager1_speed_km_s"),
            voyager_merged::COMP_DENSITY_N_CC => Some("voyager1_density_n_cc"),
            voyager_merged::COMP_TEMP_K => Some("voyager1_temp_k"),
            voyager_merged::COMP_DISTANCE_AU => Some("voyager1_distance_au"),
            voyager_merged::COMP_HGI_LAT_DEG => Some("voyager1_hgi_lat_deg"),
            voyager_merged::COMP_HGI_LON_DEG => Some("voyager1_hgi_lon_deg"),
            voyager_merged::COMP_FLUX_1 => Some("voyager1_flux_0_57_1_78_mev"),
            voyager_merged::COMP_FLUX_2 => Some("voyager1_flux_3_40_17_6_mev"),
            voyager_merged::COMP_FLUX_3 => Some("voyager1_flux_22_0_31_0_mev"),
            voyager_merged::COMP_FLUX_4 => Some("voyager1_flux_3_000_4_600_mev"),
            voyager_merged::COMP_FLUX_5 => Some("voyager1_flux_4_600_6_200_mev"),
            voyager_merged::COMP_FLUX_6 => Some("voyager1_flux_6_200_7_700_mev"),
            voyager_merged::COMP_FLUX_7 => Some("voyager1_flux_7_700_12_800_mev"),
            voyager_merged::COMP_FLUX_8 => Some("voyager1_flux_12_800_17_900_mev"),
            voyager_merged::COMP_FLUX_9 => Some("voyager1_flux_17_900_30_000_mev"),
            voyager_merged::COMP_FLUX_10 => Some("voyager1_flux_30_000_48_000_mev"),
            voyager_merged::COMP_FLUX_11 => Some("voyager1_flux_48_000_56_000_mev"),
            voyager_merged::COMP_FLUX_12 => Some("voyager1_flux_74_471_83_661_mev"),
            voyager_merged::COMP_FLUX_13 => Some("voyager1_flux_132_834_154_911_mev"),
            voyager_merged::COMP_FLUX_14 => Some("voyager1_flux_154_911_174_866_mev"),
            voyager_merged::COMP_FLUX_15 => Some("voyager1_flux_174_866_187_713_mev"),
            voyager_merged::COMP_FLUX_16 => Some("voyager1_flux_187_713_220_475_mev"),
            voyager_merged::COMP_FLUX_17 => Some("voyager1_flux_220_475_270_050_mev"),
            voyager_merged::COMP_FLUX_18 => Some("voyager1_flux_270_050_346_034_mev"),
            voyager_merged::COMP_B_VECTOR_NT => Some("voyager1_b_vector_nt"),
            voyager_merged::COMP_BR_RTN_NT => Some("voyager1_br_rtn_nt"),
            voyager_merged::COMP_BT_RTN_NT => Some("voyager1_bt_rtn_nt"),
            voyager_merged::COMP_BN_RTN_NT => Some("voyager1_bn_rtn_nt"),
            voyager_merged::COMP_FLOW_THETA_DEG => Some("voyager1_flow_theta_deg"),
            voyager_merged::COMP_FLOW_PHI_DEG => Some("voyager1_flow_phi_deg"),
            _ => None,
        },
        "vex_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("vex_odf_observable_hz"),
            _ => None,
        },
        "galileo_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("galileo_odf_observable_hz"),
            _ => None,
        },
        "dawn_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("dawn_odf_observable_hz"),
            _ => None,
        },
        "cassini_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("cassini_odf_observable_hz"),
            _ => None,
        },
        "pioneer10_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("pioneer10_odf_observable_hz"),
            _ => None,
        },
        "pioneer11_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("pioneer11_odf_observable_hz"),
            _ => None,
        },
        "pathfinder_odf" => match comp {
            odf::COMP_OBSERVABLE => Some("pathfinder_odf_observable_hz"),
            _ => None,
        },
        "odf_serie" => match comp {
            odf::COMP_OBSERVABLE => Some("odf_serie_observable_hz"),
            _ => None,
        },
        "cassini_tnf" => match comp {
            odf::TNF_COMP_UL_PHASE => Some("cassini_tnf_ul_phase_cycles"),
            _ => None,
        },
        "maven_tnf" => match comp {
            odf::TNF_COMP_UL_PHASE => Some("maven_tnf_ul_phase_cycles"),
            _ => None,
        },
        "dart_tnf" => match comp {
            odf::TNF_COMP_UL_PHASE => Some("dart_tnf_ul_phase_cycles"),
            _ => None,
        },
        "messenger_tnf" => match comp {
            odf::TNF_COMP_UL_PHASE => Some("messenger_tnf_ul_phase_cycles"),
            _ => None,
        },
        "eht_uvfits" => match comp {
            uvfits::COMP_EHT_AA => Some("eht_uvfits_alma_aa_phase"),
            uvfits::COMP_EHT_AP => Some("eht_uvfits_apex_ap_phase"),
            _ => None,
        },
        "ams02_spec" => tdat::ams02_component_name(comp),
        "voyager_odr" => match comp {
            voyager_odr::COMP_SAMPLE => Some("voyager_odr_sample_count"),
            _ => None,
        },
        "pds3_ring_occ" => match comp {
            pds3_ring_occ::COMP_SIGNAL_RE => Some("pds3_ring_occ_signal_re"),
            pds3_ring_occ::COMP_SIGNAL_IM => Some("pds3_ring_occ_signal_im"),
            _ => None,
        },
        "galileo_odr" => match comp {
            galileo_odr::COMP_AD1 => Some("galileo_odr_ad1_count"),
            galileo_odr::COMP_AD2 => Some("galileo_odr_ad2_count"),
            galileo_odr::COMP_AD3 => Some("galileo_odr_ad3_count"),
            galileo_odr::COMP_AD4 => Some("galileo_odr_ad4_count"),
            _ => None,
        },
        "cassini_rsr" => match comp {
            cassini_rsr::COMP_I => Some("cassini_rsr_i_count"),
            cassini_rsr::COMP_Q => Some("cassini_rsr_q_count"),
            _ => None,
        },
        "flac" => match comp {
            flac::COMP_PCM => Some("nrs_hydrophone_pcm"),
            _ => None,
        },
        "bidsleep" => match comp {
            bidsleep::COMP_MX => Some("bidsleep_mx_ms2"),
            bidsleep::COMP_MY => Some("bidsleep_my_ms2"),
            bidsleep::COMP_MZ => Some("bidsleep_mz_ms2"),
            _ => None,
        },
        "fits_velocity" => match comp {
            0 => Some("bison_pmode_velocity_m_s"),
            _ => None,
        },
        "las" => match comp {
            crate::geo::COMP_LAS_X => Some("las_x_icrs_m"),
            crate::geo::COMP_LAS_Y => Some("las_y_icrs_m"),
            crate::geo::COMP_LAS_Z => Some("las_z_icrs_m"),
            crate::geo::COMP_LAS_INTENSITY => Some("las_intensity_dn"),
            crate::geo::COMP_LAS_CLASSIFICATION => Some("las_classification"),
            _ => None,
        },
        "kasi" => kasi::component_name(comp),
        "wqp_result" => wqp_result::component_name(comp),
        "fink" => fink::component_name(comp),
        "fink_cutout" => fink_cutout::component_name(comp),
        "aia_cutout" => aia_cutout::component_name(comp),
        "jaxa_gpm_ku" => jaxa_gpm_ku::component_name(comp),
        "eea_noise" => eea_noise::component_name(comp),
        "gaia_rrl" => gaia_rrl::component_name(comp),
        "soho_lasco_cme" => soho_lasco::component_name(comp),
        "swpc_radio_bursts" => radio_burst::component_name(comp),
        "callisto" => callisto::component_name(comp),
        "wdc_ae" => wdc_ae::component_name(comp),
        "substorm" => substorm::component_name(comp),
        "bpa_gic" => bpa_gic::component_name(comp),
        "cdaweb_tec" => cdaweb_tec::component_name(comp),
        "masie_ice_extent" => masie::component_name(comp),
        "cdaweb_roti" => cdaweb_roti::component_name(comp),
        "impc_roti" => cdaweb_roti::impc_roti_component_name(comp),
        "goes16_mag" => goes16_mag::component_name(comp),
        "poes19_meped" => poes19_meped::component_name(comp),
        "themis_mag" => themis_mag::component_name(comp),
        "carisma_mag" => carisma_mag::component_name(comp),
        "mcon_event" => mcon_event::component_name(comp),
        "swarm_fac" => swarm_fac::component_name(comp),
        "superdarn_cpcp" => superdarn_cpcp::component_name(comp),
        "superdarn_cpcp_nc" => superdarn_cpcp::component_name(comp),
        "supermag_index" => supermag_index::component_name(comp),
        "swpc_efield" => swpc_efield::component_name(comp),
        "usgs_geomag_efield" => usgs_geomag::component_name(comp),
        "ssusi_aurora" => ssusi_aurora::component_name(comp),
        "ampere_fac" => ampere_fac::component_name(comp),
        "dmsp16_ssj" => dmsp16_ssj::component_name(comp),
        "dmsp17_ssj" => dmsp16_ssj::component_name_for("dmsp17_ssj", comp),
        "dmsp18_ssj" => dmsp16_ssj::component_name_for("dmsp18_ssj", comp),
        "pcn" => pcn::component_name(comp),
        "oe417" => oe417::component_name(comp),
        "viking_grav" => viking_grav::component_name(comp),
        "agrav" => agrav::component_name(comp),
        "fermi_4lac" => fermi_4lac::component_name(comp),
        "fdsn_event" => fdsn_event::component_name(comp),
        "gfc" => gfc::component_name(comp),
        "vlf_awesome" => vlf_awesome::component_name(comp),
        "vnrd" => vnrd::component_name(comp),
        _ => None,
    }
}

pub fn geo_series_parse_bin(format: &str, bytes: &[u8]) -> Option<Vec<crate::geo::GeoRec>> {
    if matches!(
        format,
        "fdsn_waveform" | "iaga_text" | "emodnet_hfr" | "grid_outage_event"
    ) && let Ok(text) = std::str::from_utf8(bytes)
        && let Some(rows) = crate::geo::parse_geo_records_tsv(text)
    {
        return Some(rows);
    }
    if format == "edgar_v81_so2_emission" {
        return crate::archivar::edgar::parse_raw(bytes).ok();
    }
    if format == "esacci_sst_l4_cdr3"
        && (bytes.starts_with(b"CDF")
            || bytes.starts_with(&[0x89, b'H', b'D', b'F', 0x0d, 0x0a, 0x1a, 0x0a]))
    {
        return crate::archivar::esacci_sst::parse_raw(bytes);
    }
    match format {
        "gdp_drifter" => {
            let text = std::str::from_utf8(bytes).ok()?;
            let records = gdp_drifter::parse_tsv(text)?;
            return Some(gdp_drifter::to_geo(&records));
        }
        "hfrnet_rtv" => {
            let text = std::str::from_utf8(bytes).ok()?;
            let lsk = crate::archivar::embedded_lsk()?;
            let samples = hfrnet_rtv::parse_csv(text, &lsk)?;
            return Some(hfrnet_rtv::to_geo_rows(&samples));
        }
        "noaa_ghcn_d" => {
            let text = std::str::from_utf8(bytes).ok()?;
            return crate::geo::parse_geo_records_tsv(text);
        }
        "copernicus_cdm_obs" => {
            let text = std::str::from_utf8(bytes).ok()?;
            if let Some(rows) = crate::geo::parse_geo_records_tsv(text) {
                return Some(rows);
            }
            let lsk = crate::archivar::embedded_lsk()?;
            let recs = if text.contains("observed_variable") {
                crate::copernicus::parse_cdm_obs(text, &lsk)
            } else {
                crate::copernicus::parse_imma1(text, &lsk)
            };
            return if recs.is_empty() { None } else { Some(recs) };
        }
        "opensensemap_temperatur" => return crate::geo::parse_opensensemap_json(bytes),
        "ooi_pco2" => return crate::geo::parse_ooi_pco2_csv(bytes),
        "hadisst_sst" => return crate::archivar::hadisst::parse_raw(bytes),
        "kpvt_synoptic_grid" => return crate::archivar::kpvt_synoptic::parse_raw(bytes),
        "mwo_mag_mp" => {
            return crate::archivar::mwo_mag::parse_raw(bytes, crate::archivar::mwo_mag::Kind::Mp);
        }
        "mwo_mag_dp" => {
            return crate::archivar::mwo_mag::parse_raw(bytes, crate::archivar::mwo_mag::Kind::Dp);
        }
        "glm_l1b" => return crate::archivar::glm_l1b::parse_raw(bytes),
        "kyoto_pressure" => return crate::archivar::kyoto_pressure::parse_zip(bytes),
        "superdarn_rawacf" => return crate::archivar::superdarn_rawacf::parse_raw(bytes),
        _ => {}
    }
    if format == "ghsl_built_s"
        && (bytes.starts_with(b"II")
            || bytes.starts_with(b"MM")
            || bytes.starts_with(b"PK\x03\x04"))
    {
        let t = crate::archivar::ghsl::epoch_tdb().ok()?;
        return crate::archivar::ghsl::parse_raw(bytes, t, 1, usize::MAX).ok();
    }
    let magic = crate::geo::magic_of(format)?;
    crate::geo::parse_bin(magic, bytes)
}

pub fn geo_series_component_key(format: &str, comp: u32) -> Option<String> {
    match format {
        "eionet_cdr" => eionet_cdr::series_name(comp),
        _ => geo_series_component_name(format, comp).map(str::to_string),
    }
}

pub fn geo_series_component_name(format: &str, comp: u32) -> Option<&'static str> {
    match format {
        "gdp_drifter" => gdp_drifter::component_name(comp),
        "eionet_cdr" => eionet_cdr::component_name(comp),
        "hfrnet_rtv" => hfrnet_rtv::component_name(comp),
        "emodnet_hfr" => emodnet_hfr::component_name(comp),
        "decaps_dr2_stars" => crate::decaps::component_name(comp),
        "edgar_v81_so2_emission" => match comp {
            1 => Some("edgar_v81_so2_emission_kg_m2_s"),
            _ => None,
        },
        "toar_surface_o3" => match comp {
            crate::geo::COMP_TOAR_O3 => Some("toar_surface_o3_ppb"),
            _ => None,
        },
        "bgr_infrasound" => match comp {
            crate::geo::COMP_BGR_AZIM => Some("bgr_infrasound_back_azimuth_deg"),
            crate::geo::COMP_BGR_VAPP => Some("bgr_infrasound_apparent_velocity_ms"),
            crate::geo::COMP_BGR_RMS => Some("bgr_infrasound_rms_amplitude_pa"),
            crate::geo::COMP_BGR_FREQ => Some("bgr_infrasound_center_frequency_hz"),
            _ => None,
        },
        "noaa_nrs_psd" => match comp {
            crate::geo::COMP_NRS_PSD => Some("noaa_nrs_psd_db"),
            _ => None,
        },
        "onc_hydrophone_psd" => match comp {
            crate::geo::COMP_ONC_PSD => Some("onc_hydrophone_psd_db"),
            _ => None,
        },
        "superdarn_fitacf" => match comp {
            crate::geo::COMP_SDARN_V => Some("superdarn_fitacf_los_velocity_ms"),
            _ => None,
        },
        "superdarn_rawacf" => match comp {
            crate::geo::COMP_SDARN_POWER => Some("superdarn_rawacf_lag0_power_db"),
            _ => None,
        },
        "fdsn_waveform" => match comp {
            crate::geo::COMP_FDSN_BHZ => Some("fdsn_waveform_bhz_ms"),
            crate::geo::COMP_FDSN_BDF => Some("fdsn_waveform_bdf_pa"),
            _ => None,
        },
        "ceein_infrasound" => match comp {
            crate::geo::COMP_CEIN_BDF => Some("ceein_infrasound_pressure_pa"),
            _ => None,
        },
        "fmi_gic" => match comp {
            crate::geo::COMP_GIC_A => Some("fmi_gic_a"),
            _ => None,
        },
        "fmi_gic_1min" => match comp {
            crate::geo::COMP_GIC_1MIN_A => Some("fmi_gic_1min_a"),
            _ => None,
        },
        "fmi_image_mag" => match comp {
            crate::geo::COMP_IMAGE_DXDT => Some("fmi_image_mag_dxdt"),
            _ => None,
        },
        "iers_eop_c04_lod" => match comp {
            crate::geo::COMP_IERS_LOD => Some("iers_eop_lod_s"),
            _ => None,
        },
        "black_marble_vnp46a3_nightlight" => match comp {
            crate::geo::COMP_VNP46A3_NIGHTLIGHT => Some("vnp46a3_nightlight_nw_cm2_sr"),
            _ => None,
        },
        "ghsl_built_s" => match comp {
            crate::geo::COMP_GHSL_BUILT => Some("ghsl_built_surface_m2"),
            _ => None,
        },
        "epa_aqs_pm25" => match comp {
            crate::geo::COMP_EPA_AQS_PM25 => Some("epa_aqs_pm25_ug_m3"),
            _ => None,
        },
        "epa_aqs_voc" => match comp {
            42153 => Some("epa_aqs_voc_42153"),
            43000 => Some("epa_aqs_voc_43000"),
            43102 => Some("epa_aqs_voc_43102"),
            43202 => Some("epa_aqs_voc_43202"),
            43203 => Some("epa_aqs_voc_43203"),
            43204 => Some("epa_aqs_voc_43204"),
            43205 => Some("epa_aqs_voc_43205"),
            43206 => Some("epa_aqs_voc_43206"),
            43207 => Some("epa_aqs_voc_43207"),
            43208 => Some("epa_aqs_voc_43208"),
            43209 => Some("epa_aqs_voc_43209"),
            43212 => Some("epa_aqs_voc_43212"),
            43214 => Some("epa_aqs_voc_43214"),
            43216 => Some("epa_aqs_voc_43216"),
            43217 => Some("epa_aqs_voc_43217"),
            43218 => Some("epa_aqs_voc_43218"),
            43220 => Some("epa_aqs_voc_43220"),
            43221 => Some("epa_aqs_voc_43221"),
            43224 => Some("epa_aqs_voc_43224"),
            43226 => Some("epa_aqs_voc_43226"),
            43227 => Some("epa_aqs_voc_43227"),
            43230 => Some("epa_aqs_voc_43230"),
            43231 => Some("epa_aqs_voc_43231"),
            43232 => Some("epa_aqs_voc_43232"),
            43233 => Some("epa_aqs_voc_43233"),
            43235 => Some("epa_aqs_voc_43235"),
            43238 => Some("epa_aqs_voc_43238"),
            43242 => Some("epa_aqs_voc_43242"),
            43243 => Some("epa_aqs_voc_43243"),
            43244 => Some("epa_aqs_voc_43244"),
            43247 => Some("epa_aqs_voc_43247"),
            43248 => Some("epa_aqs_voc_43248"),
            43249 => Some("epa_aqs_voc_43249"),
            43250 => Some("epa_aqs_voc_43250"),
            43252 => Some("epa_aqs_voc_43252"),
            43253 => Some("epa_aqs_voc_43253"),
            43256 => Some("epa_aqs_voc_43256"),
            43257 => Some("epa_aqs_voc_43257"),
            43261 => Some("epa_aqs_voc_43261"),
            43262 => Some("epa_aqs_voc_43262"),
            43263 => Some("epa_aqs_voc_43263"),
            43280 => Some("epa_aqs_voc_43280"),
            43284 => Some("epa_aqs_voc_43284"),
            43285 => Some("epa_aqs_voc_43285"),
            43291 => Some("epa_aqs_voc_43291"),
            43335 => Some("epa_aqs_voc_43335"),
            43372 => Some("epa_aqs_voc_43372"),
            43373 => Some("epa_aqs_voc_43373"),
            43396 => Some("epa_aqs_voc_43396"),
            43438 => Some("epa_aqs_voc_43438"),
            43441 => Some("epa_aqs_voc_43441"),
            43447 => Some("epa_aqs_voc_43447"),
            43502 => Some("epa_aqs_voc_43502"),
            43503 => Some("epa_aqs_voc_43503"),
            43505 => Some("epa_aqs_voc_43505"),
            43509 => Some("epa_aqs_voc_43509"),
            43551 => Some("epa_aqs_voc_43551"),
            43552 => Some("epa_aqs_voc_43552"),
            43560 => Some("epa_aqs_voc_43560"),
            43702 => Some("epa_aqs_voc_43702"),
            43704 => Some("epa_aqs_voc_43704"),
            43801 => Some("epa_aqs_voc_43801"),
            43802 => Some("epa_aqs_voc_43802"),
            43803 => Some("epa_aqs_voc_43803"),
            43804 => Some("epa_aqs_voc_43804"),
            43806 => Some("epa_aqs_voc_43806"),
            43811 => Some("epa_aqs_voc_43811"),
            43812 => Some("epa_aqs_voc_43812"),
            43813 => Some("epa_aqs_voc_43813"),
            43814 => Some("epa_aqs_voc_43814"),
            43815 => Some("epa_aqs_voc_43815"),
            43817 => Some("epa_aqs_voc_43817"),
            43818 => Some("epa_aqs_voc_43818"),
            43819 => Some("epa_aqs_voc_43819"),
            43820 => Some("epa_aqs_voc_43820"),
            43821 => Some("epa_aqs_voc_43821"),
            43823 => Some("epa_aqs_voc_43823"),
            43824 => Some("epa_aqs_voc_43824"),
            43826 => Some("epa_aqs_voc_43826"),
            43828 => Some("epa_aqs_voc_43828"),
            43829 => Some("epa_aqs_voc_43829"),
            43830 => Some("epa_aqs_voc_43830"),
            43831 => Some("epa_aqs_voc_43831"),
            43832 => Some("epa_aqs_voc_43832"),
            43835 => Some("epa_aqs_voc_43835"),
            43836 => Some("epa_aqs_voc_43836"),
            43838 => Some("epa_aqs_voc_43838"),
            43839 => Some("epa_aqs_voc_43839"),
            43843 => Some("epa_aqs_voc_43843"),
            43844 => Some("epa_aqs_voc_43844"),
            43852 => Some("epa_aqs_voc_43852"),
            43860 => Some("epa_aqs_voc_43860"),
            43861 => Some("epa_aqs_voc_43861"),
            43954 => Some("epa_aqs_voc_43954"),
            43960 => Some("epa_aqs_voc_43960"),
            45109 => Some("epa_aqs_voc_45109"),
            45201 => Some("epa_aqs_voc_45201"),
            45202 => Some("epa_aqs_voc_45202"),
            45203 => Some("epa_aqs_voc_45203"),
            45204 => Some("epa_aqs_voc_45204"),
            45207 => Some("epa_aqs_voc_45207"),
            45208 => Some("epa_aqs_voc_45208"),
            45209 => Some("epa_aqs_voc_45209"),
            45210 => Some("epa_aqs_voc_45210"),
            45211 => Some("epa_aqs_voc_45211"),
            45212 => Some("epa_aqs_voc_45212"),
            45213 => Some("epa_aqs_voc_45213"),
            45218 => Some("epa_aqs_voc_45218"),
            45219 => Some("epa_aqs_voc_45219"),
            45220 => Some("epa_aqs_voc_45220"),
            45225 => Some("epa_aqs_voc_45225"),
            45801 => Some("epa_aqs_voc_45801"),
            45805 => Some("epa_aqs_voc_45805"),
            45806 => Some("epa_aqs_voc_45806"),
            45807 => Some("epa_aqs_voc_45807"),
            45809 => Some("epa_aqs_voc_45809"),
            45810 => Some("epa_aqs_voc_45810"),
            46201 => Some("epa_aqs_voc_46201"),
            _ => None,
        },
        "igets" => match comp {
            crate::geo::COMP_IGETS_G => Some("igets_gravity_nm_s2"),
            _ => None,
        },
        "hinet" => match comp {
            crate::geo::COMP_HINET_U => Some("hinet_velocity_u_ms"),
            crate::geo::COMP_HINET_E => Some("hinet_velocity_e_ms"),
            crate::geo::COMP_HINET_N => Some("hinet_velocity_n_ms"),
            _ => None,
        },
        "iss_lis" => match comp {
            crate::geo::COMP_ISSLIS_FLASH_RAD => Some("iss_lis_flash_radiance_uj_sr_m2_um"),
            _ => None,
        },
        "lis_otd" => match comp {
            crate::geo::COMP_LISOTD_FLASH_RAD => Some("lis_otd_flash_radiance_uj_sr"),
            _ => None,
        },
        "trmm_lis" => match comp {
            crate::geo::COMP_TRMMLIS_FLASH_RAD => Some("trmm_lis_flash_radiance_uj_sr_m2_um"),
            _ => None,
        },
        "glm_l1b" => match comp {
            crate::geo::COMP_GLML1B_FLASH_ENERGY => Some("glm_l1b_flash_radiant_energy_j"),
            _ => None,
        },
        "glm_l2" => match comp {
            crate::geo::COMP_GLML2_FLASH_ENERGY => Some("glm_l2_flash_radiant_energy_j"),
            _ => None,
        },
        "gosat_tanso3" => match comp {
            crate::geo::COMP_GOSAT_FOCUS_BAND1 => {
                Some("gosat_tanso3_radiance_focus_band1_w_m2_sr_um")
            }
            crate::geo::COMP_GOSAT_FOCUS_BAND2 => {
                Some("gosat_tanso3_radiance_focus_band2_w_m2_sr_um")
            }
            crate::geo::COMP_GOSAT_FOCUS_BAND3 => {
                Some("gosat_tanso3_radiance_focus_band3_w_m2_sr_um")
            }
            crate::geo::COMP_GOSAT_WIDE_BAND1 => {
                Some("gosat_tanso3_radiance_wide_band1_w_m2_sr_um")
            }
            crate::geo::COMP_GOSAT_WIDE_BAND2 => {
                Some("gosat_tanso3_radiance_wide_band2_w_m2_sr_um")
            }
            crate::geo::COMP_GOSAT_WIDE_BAND3 => {
                Some("gosat_tanso3_radiance_wide_band3_w_m2_sr_um")
            }
            _ => None,
        },
        "argo_bgc" => match comp {
            crate::geo::COMP_ARGO_DOXY => Some("argo_dac_bgc_doxy_umol_kg"),
            crate::geo::COMP_ARGO_NITRATE => Some("argo_dac_bgc_nitrate_umol_kg"),
            crate::geo::COMP_ARGO_CHLA => Some("argo_dac_bgc_chla_mg_m3"),
            crate::geo::COMP_ARGO_BBP700 => Some("argo_dac_bgc_bbp700_m1"),
            crate::geo::COMP_ARGO_PH_TOTAL => Some("argo_dac_bgc_ph_total"),
            _ => None,
        },
        "noaa_wod" => match comp {
            crate::geo::COMP_WOD_TEMP => Some("wod_temperature_degc"),
            crate::geo::COMP_WOD_PSAL => Some("wod_salinity_psu"),
            crate::geo::COMP_WOD_DOXY => Some("wod_oxygen_ml_l"),
            _ => None,
        },
        "supermag_1m" => match comp {
            crate::geo::COMP_SMG_N_NEZ => Some("supermag_n_nez_nt"),
            crate::geo::COMP_SMG_E_NEZ => Some("supermag_e_nez_nt"),
            crate::geo::COMP_SMG_Z_NEZ => Some("supermag_z_nez_nt"),
            crate::geo::COMP_SMG_N_GEO => Some("supermag_n_geo_nt"),
            crate::geo::COMP_SMG_E_GEO => Some("supermag_e_geo_nt"),
            crate::geo::COMP_SMG_Z_GEO => Some("supermag_z_geo_nt"),
            _ => None,
        },
        "iaga_text" => match comp {
            crate::geo::COMP_IAGA_X => Some("iaga_x_nt"),
            crate::geo::COMP_IAGA_Y => Some("iaga_y_nt"),
            crate::geo::COMP_IAGA_Z => Some("iaga_z_nt"),
            crate::geo::COMP_IAGA_F => Some("iaga_f_nt"),
            crate::geo::COMP_IAGA_H => Some("iaga_h_nt"),
            crate::geo::COMP_IAGA_D => Some("iaga_d_arcmin"),
            _ => None,
        },
        "noaa_ghcn_d" => match comp {
            crate::geo::COMP_GHCN_TMAX => Some("noaa_ghcn_d_tmax_c"),
            crate::geo::COMP_GHCN_TMIN => Some("noaa_ghcn_d_tmin_c"),
            crate::geo::COMP_GHCN_PRCP => Some("noaa_ghcn_d_prcp_mm"),
            crate::geo::COMP_GHCN_SNOW => Some("noaa_ghcn_d_snow_mm"),
            crate::geo::COMP_GHCN_SNWD => Some("noaa_ghcn_d_snwd_mm"),
            _ => None,
        },
        "noaa_gsod" => match comp {
            crate::geo::COMP_GSOD_TEMP => Some("noaa_gsod_temp_c"),
            crate::geo::COMP_GSOD_DEWP => Some("noaa_gsod_dewp_c"),
            crate::geo::COMP_GSOD_SLP => Some("noaa_gsod_slp_hpa"),
            crate::geo::COMP_GSOD_WDSP => Some("noaa_gsod_wdsp_ms"),
            crate::geo::COMP_GSOD_GUST => Some("noaa_gsod_gust_ms"),
            crate::geo::COMP_GSOD_TMAX => Some("noaa_gsod_max_c"),
            crate::geo::COMP_GSOD_TMIN => Some("noaa_gsod_min_c"),
            crate::geo::COMP_GSOD_PRCP => Some("noaa_gsod_prcp_mm"),
            _ => None,
        },
        "noaa_isd" => match comp {
            crate::geo::COMP_ISD_TEMP => Some("noaa_isd_temp_c"),
            crate::geo::COMP_ISD_DEWP => Some("noaa_isd_dewp_c"),
            crate::geo::COMP_ISD_WDIR => Some("noaa_isd_wdir_deg"),
            crate::geo::COMP_ISD_WSPD => Some("noaa_isd_wspd_ms"),
            crate::geo::COMP_ISD_SLP => Some("noaa_isd_slp_hpa"),
            _ => None,
        },
        "us_crn_hourly" => match comp {
            crate::geo::COMP_USCRN_TEMP => Some("us_crn_hourly_temp_c"),
            _ => None,
        },
        "opensensemap_temperatur" => match comp {
            crate::geo::COMP_OSM_TEMP => Some("opensensemap_temperature_c"),
            _ => None,
        },
        "osm_nodes" => match comp {
            crate::geo::COMP_OSM_PBF_NODE => Some("osm_node"),
            _ => None,
        },
        "copernicus_cdm_obs" => crate::copernicus::component_name(comp),
        "cosmic_ro" => match comp {
            crate::geo::COMP_COSMIC_REFRACT => Some("cosmic_ro_refractivity_n_units"),
            crate::geo::COMP_COSMIC_TEMP => Some("cosmic_ro_temperature_k"),
            crate::geo::COMP_COSMIC_PRES => Some("cosmic_ro_pressure_hpa"),
            _ => None,
        },
        "champ_plpt" => match comp {
            crate::geo::COMP_CHAMP_DENS => Some("champ_plpt_electron_density_cm3"),
            _ => None,
        },
        "champ_mag" => match comp {
            0 => Some("champ_magnetic_field_intensity_nt"),
            _ => None,
        },
        "ooi_pco2" => match comp {
            0 => Some("ooi_pco2_uatm"),
            1 => Some("hydrosphere_sst_ooi_c"),
            _ => None,
        },
        "ogimet_synop" => match comp {
            crate::geo::COMP_OGM_TEMP => Some("ogimet_synop_temp_c"),
            crate::geo::COMP_OGM_DEWP => Some("ogimet_synop_dewp_c"),
            crate::geo::COMP_OGM_WSPD => Some("ogimet_synop_wspd_ms"),
            crate::geo::COMP_OGM_SLP => Some("ogimet_synop_slp_hpa"),
            _ => None,
        },
        "nohrsc_snowfall" => match comp {
            crate::geo::COMP_NOHR_SNOWFALL => Some("nohrsc_snowfall_mm"),
            _ => None,
        },
        "esacci_sst_l4_cdr3" => match comp {
            crate::geo::COMP_ESACCI_SST => Some("esacci_sst_l4_cdr3"),
            _ => None,
        },
        "ersstv5_nino34" => match comp {
            crate::geo::COMP_ERSSTV5 => Some("ersstv5_nino34_ssta"),
            _ => None,
        },
        "hadisst_sst" => match comp {
            crate::geo::COMP_HADISST => Some("hadisst_sst"),
            _ => None,
        },
        "eaglei_outage" => match comp {
            crate::geo::COMP_EAGLEI_CUSTOMERS_OUT => Some("eaglei_customers_out"),
            _ => None,
        },
        "grid_outage_event" => crate::archivar::grid_outage::component_name(comp),
        "kpvt_synoptic_grid" => match comp {
            crate::geo::COMP_KPVT_MAP_VALUE => Some("kpvt_synoptic_value"),
            _ => None,
        },
        "mwo_mag_mp" => match comp {
            crate::geo::COMP_MWO_MP_BLOS => Some("mwo_mp_blos_t"),
            _ => None,
        },
        "mwo_mag_dp" => match comp {
            crate::geo::COMP_MWO_DP_VLOS => Some("mwo_dp_vlos_ms"),
            _ => None,
        },
        "ascat_wind" => match comp {
            crate::geo::COMP_ASCAT_WSPD => Some("ascat_wind_speed_m_s"),
            crate::geo::COMP_ASCAT_WDIR => Some("ascat_wind_direction_deg"),
            _ => None,
        },
        "cses_lap" => match comp {
            crate::geo::COMP_CSES_DENS => Some("cses_lap_electron_density_cm3"),
            crate::geo::COMP_CSES_TEMP => Some("cses_lap_electron_temp_k"),
            crate::geo::COMP_CSES_UP => Some("cses_lap_up_v"),
            crate::geo::COMP_CSES_UF => Some("cses_lap_uf_v"),
            _ => None,
        },
        "cses_efd" => match comp {
            crate::geo::COMP_CSES_EFD_ULF_EX => Some("cses_efd_ulf_ex_v_m"),
            crate::geo::COMP_CSES_EFD_ULF_EY => Some("cses_efd_ulf_ey_v_m"),
            crate::geo::COMP_CSES_EFD_ULF_EZ => Some("cses_efd_ulf_ez_v_m"),
            crate::geo::COMP_CSES_EFD_ELF_EX => Some("cses_efd_elf_ex_v_m"),
            crate::geo::COMP_CSES_EFD_ELF_EY => Some("cses_efd_elf_ey_v_m"),
            crate::geo::COMP_CSES_EFD_ELF_EZ => Some("cses_efd_elf_ez_v_m"),
            crate::geo::COMP_CSES_EFD_VLF_EX => Some("cses_efd_vlf_ex_v_m"),
            crate::geo::COMP_CSES_EFD_VLF_EY => Some("cses_efd_vlf_ey_v_m"),
            crate::geo::COMP_CSES_EFD_VLF_EZ => Some("cses_efd_vlf_ez_v_m"),
            _ => None,
        },
        "cses_hpm" => match comp {
            crate::geo::COMP_CSES_HPM_FG2_X => Some("cses_hpm_fg2_x_nt"),
            crate::geo::COMP_CSES_HPM_FG2_Y => Some("cses_hpm_fg2_y_nt"),
            crate::geo::COMP_CSES_HPM_FG2_Z => Some("cses_hpm_fg2_z_nt"),
            _ => None,
        },
        "cses_scm" => match comp {
            crate::geo::COMP_CSES_SCM_ULF_X => Some("cses_scm_ulf_x_nt"),
            crate::geo::COMP_CSES_SCM_ULF_Y => Some("cses_scm_ulf_y_nt"),
            crate::geo::COMP_CSES_SCM_ULF_Z => Some("cses_scm_ulf_z_nt"),
            _ => None,
        },
        _ => None,
    }
}

pub struct IscEvent {
    pub time: f64,
    pub lat: f64,
    pub lon: f64,
    pub depth_km: f64,
    pub magnitude: Option<f64>,
    pub mag_type: Option<String>,
}

pub fn parse_iscb_bin(bytes: &[u8]) -> Option<Vec<IscEvent>> {
    const MAGIC: [u8; 4] = *b"ISCB";
    const VERSION: u8 = 1;
    const HEADER_LEN: usize = 13;
    const REC_BYTES: usize = 56;
    const PRES_MAG: u8 = 0x01;
    const PRES_MAGTYPE: u8 = 0x02;
    const MAG_TYPE_LEN: usize = 8;
    if bytes.len() < HEADER_LEN || bytes[0..4] != MAGIC || bytes[4] != VERSION {
        return None;
    }
    let n = u64::from_le_bytes(bytes[5..13].try_into().ok()?) as usize;
    if bytes.len() != HEADER_LEN + n * REC_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let rec = bytes.get(HEADER_LEN + i * REC_BYTES..HEADER_LEN + (i + 1) * REC_BYTES)?;
        let f64_of = |r: std::ops::Range<usize>| {
            rec.get(r)
                .and_then(|x| x.try_into().ok())
                .map(f64::from_le_bytes)
        };
        let time = f64_of(8..16)?;
        let lat = f64_of(16..24)?;
        let lon = f64_of(24..32)?;
        let depth_km = f64_of(32..40)?;
        if !time.is_finite() || !lat.is_finite() || !lon.is_finite() || !depth_km.is_finite() {
            return None;
        }
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        let present = rec[0];
        let magnitude = if present & PRES_MAG != 0 {
            let v = f64_of(40..48)?;
            if v.is_finite() {
                Some(v)
            } else {
                return None;
            }
        } else {
            None
        };
        let mag_type = if present & PRES_MAGTYPE != 0 {
            let field = &rec[48..48 + MAG_TYPE_LEN];
            let end = field.iter().position(|&c| c == 0).unwrap_or(MAG_TYPE_LEN);
            let raw = &field[..end];
            if raw.is_empty() || !raw.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
                return None;
            }
            Some(String::from_utf8_lossy(raw).into_owned())
        } else {
            None
        };
        out.push(IscEvent {
            time,
            lat,
            lon,
            depth_km,
            magnitude,
            mag_type,
        });
    }
    Some(out)
}

pub struct NexradRadialSample {
    pub t: f64,
    pub az_deg: f64,
    pub el_deg: f64,
    pub range_km: f64,
    pub value: f64,
    pub kind: u32,
}

pub struct NexradLevel2 {
    pub site: Option<nexrad::NexradSite>,
    pub samples: Vec<NexradRadialSample>,
}

fn nexrad_kind(name: &[u8; 3]) -> Option<u32> {
    match name {
        b"REF" => Some(crate::geo::COMP_NXR_REF),
        b"VEL" => Some(crate::geo::COMP_NXR_VEL),
        b"SW " | b"SW\0" => Some(crate::geo::COMP_NXR_SW),
        _ => None,
    }
}

fn parse_nexrad_nxr1(bytes: &[u8]) -> Option<NexradLevel2> {
    if bytes.len() < 8 || bytes[0..4] != crate::geo::MAGIC_NXR {
        return None;
    }
    let count = u32::from_le_bytes(bytes[4..8].try_into().ok()?) as usize;
    let rec_len = 5 * 8 + 4;
    if bytes.len() != 8 + 29 + count.checked_mul(rec_len)? {
        return None;
    }
    let site_block = &bytes[8..37];
    let site = if site_block[0] == 1 {
        let stid: [u8; 4] = site_block[1..5].try_into().ok()?;
        let lat = f64::from_le_bytes(site_block[5..13].try_into().ok()?);
        let lon = f64::from_le_bytes(site_block[13..21].try_into().ok()?);
        let alt = f64::from_le_bytes(site_block[21..29].try_into().ok()?);
        if !lat.is_finite() || !lon.is_finite() || !alt.is_finite() {
            return None;
        }
        Some(nexrad::NexradSite {
            stid,
            lat_deg: lat,
            lon_deg: lon,
            alt_m: alt,
        })
    } else {
        None
    };
    let mut samples = Vec::with_capacity(count);
    let mut off = 37usize;
    for _ in 0..count {
        let t = f64::from_le_bytes(bytes[off..off + 8].try_into().ok()?);
        let az = f64::from_le_bytes(bytes[off + 8..off + 16].try_into().ok()?);
        let el = f64::from_le_bytes(bytes[off + 16..off + 24].try_into().ok()?);
        let range = f64::from_le_bytes(bytes[off + 24..off + 32].try_into().ok()?);
        let value = f64::from_le_bytes(bytes[off + 32..off + 40].try_into().ok()?);
        let kind = u32::from_le_bytes(bytes[off + 40..off + 44].try_into().ok()?);
        if !t.is_finite()
            || !az.is_finite()
            || !el.is_finite()
            || !range.is_finite()
            || !value.is_finite()
        {
            return None;
        }
        samples.push(NexradRadialSample {
            t,
            az_deg: az,
            el_deg: el,
            range_km: range,
            value,
            kind,
        });
        off += rec_len;
    }
    Some(NexradLevel2 { site, samples })
}

pub fn parse_nexrad_level2_bin(bytes: &[u8]) -> Option<NexradLevel2> {
    if bytes.starts_with(&crate::geo::MAGIC_NXR) {
        return parse_nexrad_nxr1(bytes);
    }
    let volume = nexrad::parse_nexrad(bytes)?;
    let (date, time_ms) = match (volume.date, volume.time_ms) {
        (Some(d), Some(t)) => (d, t),
        _ => return None,
    };
    let t = (date as f64 - 1.0) * 86400.0 + time_ms as f64 / 1000.0;
    if !t.is_finite() {
        return None;
    }
    let site = volume.stid.and_then(|stid| nexrad::nexrad_site(&stid));
    let mut out = Vec::new();
    for radial in &volume.radials {
        for moment in &radial.moments {
            let Some(kind) = nexrad_kind(&moment.name) else {
                continue;
            };
            if moment.scale == 0.0 || !moment.scale.is_finite() || !moment.offset.is_finite() {
                continue;
            }
            for (g, raw) in moment.values.iter().enumerate() {
                if *raw == 0 || *raw == 1 {
                    continue;
                }
                let value = (*raw as f64 - moment.offset as f64) / moment.scale as f64;
                let range_km = moment.first_gate_km as f64 + g as f64 * moment.gate_width_km as f64;
                if !value.is_finite() || !range_km.is_finite() {
                    continue;
                }
                out.push(NexradRadialSample {
                    t,
                    az_deg: radial.az_angle_deg as f64,
                    el_deg: radial.el_angle_deg as f64,
                    range_km,
                    value,
                    kind,
                });
            }
        }
    }
    if out.is_empty() {
        return None;
    }
    Some(NexradLevel2 { site, samples: out })
}

pub fn nexrad_component_name(kind: u32) -> Option<&'static str> {
    match kind {
        crate::geo::COMP_NXR_REF => Some("nexrad_level2_ref_dbz"),
        crate::geo::COMP_NXR_VEL => Some("nexrad_level2_vel_ms"),
        crate::geo::COMP_NXR_SW => Some("nexrad_level2_sw_ms"),
        _ => None,
    }
}

pub fn gbco_threads(body_name: &str, recs: &[crate::geo::GbcoRec]) -> Vec<StationThread> {
    recs.iter()
        .map(|r| StationThread {
            body_name: body_name.to_string(),
            lat: r.lat,
            lon: r.lon,
            alt: r.elev,
        })
        .collect()
}

pub fn station_view(threads: &[StationThread]) -> String {
    let mut out = String::new();
    for t in threads {
        if t.alt < 0.0 {
            out.push_str(&format!(
                "{} @ {},{}: surface elevation {} m — depth {} m below the datum\n",
                t.body_name, t.lat, t.lon, t.alt, -t.alt
            ));
        } else {
            out.push_str(&format!(
                "{} @ {},{}: surface elevation {} m\n",
                t.body_name, t.lat, t.lon, t.alt
            ));
        }
    }
    out
}

pub fn jlast(json: &JsonVal, key: &str) -> Option<f64> {
    if let Some((target_path, final_key)) = key.rsplit_once('.') {
        let parent = if target_path.is_empty() {
            json
        } else {
            jpath_val(json, target_path)?
        };
        if let JsonVal::Arr(arr) = parent {
            return arr.last().and_then(|v| {
                if let JsonVal::Obj(o) = v {
                    o.get(final_key).and_then(scalar_of)
                } else {
                    scalar_of(v)
                }
            });
        }
        return None;
    }
    match json {
        JsonVal::Arr(arr) => arr.last().and_then(|v| match v {
            JsonVal::Obj(o) => o.get(key).and_then(scalar_of),
            other => scalar_of(other),
        }),
        JsonVal::Obj(map) => map.get(key).and_then(|v| {
            if let JsonVal::Arr(a) = v {
                a.last().and_then(scalar_of)
            } else {
                None
            }
        }),
        _ => None,
    }
}

pub fn jfirst(json: &JsonVal, key: &str) -> Option<f64> {
    if let Some((prefix, final_key)) = key.rsplit_once('.') {
        let parent = if prefix.is_empty() {
            json
        } else {
            jpath_val(json, prefix)?
        };
        if let JsonVal::Arr(arr) = parent {
            return arr.first().and_then(|v| match v {
                JsonVal::Obj(o) => o.get(final_key).and_then(scalar_of),
                other => scalar_of(other),
            });
        }
        return None;
    }
    match json {
        JsonVal::Arr(arr) => arr.first().and_then(|v| match v {
            JsonVal::Obj(o) => o.get(key).and_then(scalar_of),
            other => scalar_of(other),
        }),
        JsonVal::Obj(map) => map.get(key).and_then(|v| {
            if let JsonVal::Arr(a) = v {
                a.first().and_then(scalar_of)
            } else {
                None
            }
        }),
        _ => None,
    }
}

pub fn row_matches(el: &JsonVal, fk: &str, fv: &str) -> bool {
    let JsonVal::Obj(map) = el else {
        return false;
    };
    match map.get(fk) {
        Some(JsonVal::Str(s)) => {
            if fk == "source" {
                s.eq_ignore_ascii_case(fv)
            } else {
                s == fv
            }
        }
        Some(JsonVal::Num(n)) => fv.parse::<f64>() == Ok(*n),
        _ => false,
    }
}

pub fn row_value(el: &JsonVal, key: &str) -> Option<f64> {
    match el {
        JsonVal::Obj(o) => o.get(key).and_then(scalar_of),
        other => scalar_of(other),
    }
}

pub fn jfirst_where(json: &JsonVal, key: &str, filter: Option<&(String, String)>) -> Option<f64> {
    let Some((fk, fv)) = filter else {
        return jfirst(json, key);
    };
    if let Some((prefix, final_key)) = key.rsplit_once('.') {
        let parent = if prefix.is_empty() {
            json
        } else {
            jpath_val(json, prefix)?
        };
        let JsonVal::Arr(arr) = parent else {
            return None;
        };
        return arr
            .iter()
            .find(|v| row_matches(v, fk, fv))
            .and_then(|v| row_value(v, final_key));
    }
    let JsonVal::Arr(arr) = json else {
        return None;
    };
    arr.iter()
        .find(|v| row_matches(v, fk, fv))
        .and_then(|v| row_value(v, key))
}

pub fn jlast_where(json: &JsonVal, key: &str, filter: Option<&(String, String)>) -> Option<f64> {
    let Some((fk, fv)) = filter else {
        return jlast(json, key);
    };
    if let Some((prefix, final_key)) = key.rsplit_once('.') {
        let parent = if prefix.is_empty() {
            json
        } else {
            jpath_val(json, prefix)?
        };
        let JsonVal::Arr(arr) = parent else {
            return None;
        };
        return arr
            .iter()
            .rev()
            .find(|v| row_matches(v, fk, fv))
            .and_then(|v| row_value(v, final_key));
    }
    let JsonVal::Arr(arr) = json else {
        return None;
    };
    arr.iter()
        .rev()
        .find(|v| row_matches(v, fk, fv))
        .and_then(|v| row_value(v, key))
}

pub fn kernel_id_of(name: &str) -> Option<u8> {
    match name {
        "inverse-square" => Some(0),
        "gaussian-inverse-square" => Some(1),
        "point" => Some(2),
        "erfc" => Some(3),
        "exponential-decay" => Some(4),
        "patch-levy" => Some(5),
        "inverse-linear" => Some(6),
        _ => None,
    }
}

fn edf_force_unit(unit: &str) -> Option<(&'static str, &'static str, f64, f64)> {
    match unit {
        "V" => Some(("electric", "V", 1.0, 0.0)),
        "mV" => Some(("electric", "V", 1.0e-3, 0.0)),
        "uV" | "µV" | "μV" => Some(("electric", "V", 1.0e-6, 0.0)),
        "nV" => Some(("electric", "V", 1.0e-9, 0.0)),
        "degC" | "°C" => Some(("thermal", "K", 1.0, 273.15)),
        _ => None,
    }
}

pub fn edf_emit_channels(
    bytes: &[u8],
    position: &Position,
    epoch: f64,
    tau: f64,
) -> Vec<(Channel, FieldConfig)> {
    edf_emit_channels_with_electrodes(bytes, &[], None, position, epoch, tau)
}

pub fn edf_emit_channels_with_electrodes(
    bytes: &[u8],
    electrodes: &[crate::archivar::electrodes::Electrode],
    coordsystem: Option<&crate::archivar::electrodes::CoordSystem>,
    position: &Position,
    epoch: f64,
    tau: f64,
) -> Vec<(Channel, FieldConfig)> {
    let Some(header) = crate::archivar::edf::parse_edf(bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, signal) in header.signals.iter().enumerate() {
        let Some((_, unit, scale, offset)) = edf_force_unit(&signal.unit) else {
            eprintln!(
                "edf: signal '{}' unit '{}' maps to no force — skipped",
                signal.label, signal.unit
            );
            continue;
        };
        let samples = crate::archivar::edf::signal_samples(bytes, &header, idx);
        if samples.is_empty() {
            continue;
        }
        let name = if signal.label.is_empty() {
            format!("e{idx}")
        } else {
            signal.label.clone()
        };
        let fc = FieldConfig {
            key: name.clone(),
            name: name.clone(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: unit.to_string(),
            freq: crate::spectral::SPECTRAL_NO_BAND,
            bin_width: crate::spectral::SPECTRAL_NO_BAND,
            fold: None,
            aperture: Aperture::None,
        };
        let channel_position = match coordsystem {
            Some(cs) => match electrodes.iter().find(|e| e.name == signal.label) {
                Some(e) => Position::Electrode {
                    system: cs.system.clone(),
                    units: cs.units.clone(),
                    x: e.x,
                    y: e.y,
                    z: e.z,
                },
                None => position.clone(),
            },
            None => position.clone(),
        };
        for raw in samples.iter().flatten().copied() {
            if !raw.is_finite() {
                continue;
            }
            let value = raw * scale + offset;
            if !value.is_finite() {
                continue;
            }
            out.push((
                Channel {
                    name: name.clone(),
                    value,
                    position: channel_position.clone(),
                    epoch,
                    z: 0.0,
                    freq: crate::spectral::SPECTRAL_NO_BAND,
                    bin_width: crate::spectral::SPECTRAL_NO_BAND,
                    station_code: Some(signal.label.clone()),
                },
                fc.clone(),
            ));
        }
    }
    out
}

pub fn extract_fields(ext: &Extract) -> Vec<FieldConfig> {
    match ext {
        Extract::Map { fields, .. }
        | Extract::CelestialMap { fields, .. }
        | Extract::Rows { fields, .. }
        | Extract::Flatten { fields, .. }
        | Extract::CmrPolygon { fields, .. }
        | Extract::CelestialPolygon { fields, .. }
        | Extract::KeplerMap { fields, .. }
        | Extract::ProfileMap { fields, .. }
        | Extract::EpnCore { fields, .. } => fields.clone(),
        Extract::Volume { .. } => Vec::new(),
        Extract::Field(fc)
        | Extract::First(fc, _)
        | Extract::Last(fc, _)
        | Extract::Count(fc)
        | Extract::LastRow(fc)
        | Extract::ObjLast(fc)
        | Extract::Path(fc)
        | Extract::Deep(fc)
        | Extract::Regex(fc) => vec![fc.clone()],
        Extract::GeojsonEvents { outputs, tau, .. } => {
            if outputs.len() < 2 {
                return Vec::new();
            }
            vec![
                FieldConfig {
                    key: outputs[0].clone(),
                    name: outputs[0].clone(),
                    band_id: None,
                    tau: *tau,
                    tau_src: crate::archivar::types::TauSource::Measured,
                    unit: "Mw".to_string(),
                    freq: 0.0,
                    bin_width: 0.0,
                    fold: None,
                    aperture: Aperture::None,
                },
                FieldConfig {
                    key: outputs[1].clone(),
                    name: outputs[1].clone(),
                    band_id: None,
                    tau: *tau,
                    tau_src: crate::archivar::types::TauSource::Measured,
                    unit: String::new(),
                    freq: 0.0,
                    bin_width: 0.0,
                    fold: None,
                    aperture: Aperture::None,
                },
            ]
        }
        Extract::QuakeMlEvents { outputs, tau, .. } => {
            if outputs.len() < 2 {
                return Vec::new();
            }
            vec![
                FieldConfig {
                    key: outputs[0].clone(),
                    name: outputs[0].clone(),
                    band_id: None,
                    tau: *tau,
                    tau_src: crate::archivar::types::TauSource::Measured,
                    unit: "N m".to_string(),
                    freq: 0.0,
                    bin_width: 0.0,
                    fold: None,
                    aperture: Aperture::None,
                },
                FieldConfig {
                    key: outputs[1].clone(),
                    name: outputs[1].clone(),
                    band_id: None,
                    tau: *tau,
                    tau_src: crate::archivar::types::TauSource::Measured,
                    unit: "Mw".to_string(),
                    freq: 0.0,
                    bin_width: 0.0,
                    fold: None,
                    aperture: Aperture::None,
                },
            ]
        }
        _ => Vec::new(),
    }
}

pub fn extract_header(s: &str, n: &str) -> Option<String> {
    for l in s.lines() {
        if let Some(c) = l.find(':')
            && l[..c].trim().eq_ignore_ascii_case(n)
        {
            return Some(l[c + 1..].trim().to_string());
        }
    }
    None
}

pub fn split_csv_line(line: &str) -> Vec<String> {
    if line.contains('\0') {
        split_delimited_line(line, '\0')
    } else {
        split_delimited_line(line, ',')
    }
}

fn split_delimited_line(line: &str, delimiter: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(c);
            }
        } else if c == '"' {
            in_quotes = true;
        } else if c == delimiter {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

pub fn body_text(body: &str) -> String {
    match std::fs::read_to_string(body) {
        Ok(t) => t,
        Err(_) => body.to_string(),
    }
}

fn named_or_series_channels(
    src: &SourceConfig,
    body: &str,
    lsk: &crate::archivar::lsk::LeapSeconds,
) -> Option<Vec<(Channel, FieldConfig)>> {
    let mut buf = Vec::new();
    {
        use std::io::Read;
        let mut f = std::fs::File::open(body).ok()?;
        f.read_to_end(&mut buf).ok()?;
    }
    let field_for = |name: &str| {
        src.extracts.iter().find_map(|e| match e {
            Extract::Field(fc) | Extract::First(fc, _) | Extract::Last(fc, _) => {
                if fc.key == name || fc.name == name {
                    Some(fc)
                } else {
                    None
                }
            }
            _ => None,
        })
    };
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    let unix_axis = matches!(src.format.as_str(), "ae_ua" | "pds3_fixed_width");
    if let Some(series) = series_named(&src.format, &buf) {
        for row in &series.rows {
            let Some(name) = series.names.get(row.comp as usize) else {
                continue;
            };
            let Some(fc) = field_for(name) else {
                continue;
            };
            let epoch = if unix_axis {
                match lsk.unix_to_tdb(row.t) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                row.t
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value: row.value,
                    position: Position::Source,
                    epoch,
                    z: 0.0,
                    freq: row.freq,
                    bin_width: row.bin_width,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    } else if src.format == "ersstv5_nino34" {
        let text = String::from_utf8_lossy(&buf);
        let rows = crate::geo::parse_ersstv5_csv(&text, lsk);
        let body_name = src.body.clone();
        for rec in rows {
            let Some(name) = geo_series_component_name(&src.format, rec.comp) else {
                continue;
            };
            let Some(fc) = field_for(name) else {
                continue;
            };
            let position = match body_name.clone() {
                Some(body_name) => Position::Surface {
                    body_name,
                    lat: rec.lat,
                    lon: rec.lon,
                    alt: rec.alt,
                },
                None => Position::Source,
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value: rec.val,
                    position,
                    epoch: rec.t,
                    z: 0.0,
                    freq: rec.freq,
                    bin_width: rec.bin_width,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    } else if let Some(rows) = geo_series_parse_bin(&src.format, &buf) {
        let body_name = src.body.clone();
        for rec in rows {
            let Some(name) = geo_series_component_name(&src.format, rec.comp) else {
                continue;
            };
            let Some(fc) = field_for(name) else {
                continue;
            };
            let position = match body_name.clone() {
                Some(body_name) => Position::Surface {
                    body_name,
                    lat: rec.lat,
                    lon: rec.lon,
                    alt: rec.alt,
                },
                None => Position::Source,
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value: rec.val,
                    position,
                    epoch: rec.t,
                    z: 0.0,
                    freq: rec.freq,
                    bin_width: rec.bin_width,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    } else if let Some(rows) = series_parse_bin(&src.format, &buf) {
        for (t, value, comp) in rows {
            let Some(name) = series_component_name(&src.format, comp) else {
                continue;
            };
            let Some(fc) = field_for(name) else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: Position::Source,
                    epoch: t,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    if channels.is_empty() {
        None
    } else {
        Some(channels)
    }
}

pub fn csv_to_json(text: &str) -> Option<JsonVal> {
    let mut lines = text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'));
    let header_line = lines.find(|l| l.contains(',') || l.contains('\0'))?;
    let headers = split_csv_line(header_line);
    if headers.len() < 2 {
        return None;
    }
    let mut rows = Vec::new();
    for line in lines {
        if !line.contains(',') && !line.contains('\0') {
            continue;
        }
        let fields = split_csv_line(line);
        if fields.len() != headers.len() {
            continue;
        }
        let mut obj = HashMap::new();
        for (h, f) in headers.iter().zip(fields.iter()) {
            obj.insert(h.clone(), JsonVal::Str(f.clone()));
        }
        rows.push(JsonVal::Obj(obj));
    }
    Some(JsonVal::Arr(rows))
}

fn key_or_constant(key: &str, row: &JsonVal) -> Option<f64> {
    if let Some(v) = jpath(row, key) {
        return Some(v);
    }
    match key.parse::<f64>() {
        Ok(c) if c.is_finite() => Some(c),
        _ => None,
    }
}

fn region_midpoint(
    row: &JsonVal,
    min_key: &str,
    max_key: &str,
    s_region_key: &str,
    axis: usize,
) -> Option<f64> {
    let mn = if min_key.is_empty() {
        None
    } else {
        jpath(row, min_key)
    };
    let mx = if max_key.is_empty() {
        None
    } else {
        jpath(row, max_key)
    };
    if let (Some(a), Some(b)) = (mn, mx)
        && a.is_finite()
        && b.is_finite()
    {
        if axis == 0 {
            return Some((0.5 * (a + unwrap_lon(b, a))).rem_euclid(360.0));
        }
        return Some(0.5 * (a + b));
    }
    if s_region_key.is_empty() || axis > 1 {
        return None;
    }
    let (lon, lat) = stc_s_polygon_centroid(&jstr(row, s_region_key)?)?;
    match axis {
        0 => Some(lon),
        1 => Some(lat),
        _ => None,
    }
}

fn unwrap_lon(b: f64, a: f64) -> f64 {
    let mut w = b;
    while w - a > 180.0 {
        w -= 360.0;
    }
    while w - a < -180.0 {
        w += 360.0;
    }
    w
}

pub fn stc_s_polygon_centroid(s_region: &str) -> Option<(f64, f64)> {
    let body = s_region.strip_prefix("Polygon")?.trim_start();
    let tokens: Vec<&str> = body.split_whitespace().skip(1).collect();
    if tokens.len() < 4 || !tokens.len().is_multiple_of(2) {
        return None;
    }
    let mut lat_sum = 0.0f64;
    let mut lons: Vec<f64> = Vec::with_capacity(tokens.len() / 2);
    for pair in tokens.chunks(2) {
        let lon: f64 = pair[0].parse().ok()?;
        let lat: f64 = pair[1].parse().ok()?;
        if !(lon.is_finite() && lat.is_finite() && (-90.0..=90.0).contains(&lat)) {
            return None;
        }
        lons.push(lon);
        lat_sum += lat;
    }
    let anchor = lons[0];
    let mut lon_sum_normalized = 0.0f64;
    for lon in &lons {
        lon_sum_normalized += unwrap_lon(*lon, anchor);
    }
    let n = lons.len() as f64;
    Some(((lon_sum_normalized / n).rem_euclid(360.0), lat_sum / n))
}

fn tsv_cell(field: &str) -> JsonVal {
    let trimmed = field.trim().trim_matches('"');
    match trimmed.parse::<f64>() {
        Ok(n) if n.is_finite() => JsonVal::Num(n),
        _ => JsonVal::Str(trimmed.to_string()),
    }
}

pub fn tsv_to_json(text: &str) -> Option<JsonVal> {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .collect();
    let header_line = lines.first()?;
    let headers: Vec<String> = header_line.split('\t').map(str::to_string).collect();
    if headers.len() < 2 {
        return None;
    }
    let data_start = match lines.iter().position(|l| {
        let cells: Vec<&str> = l.split('\t').collect();
        !cells.is_empty() && cells.iter().all(|c| c.chars().all(|ch| ch == '-'))
    }) {
        Some(p) => p + 1,
        None => 1,
    };
    let mut rows = Vec::new();
    for line in lines.iter().skip(data_start) {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() != headers.len() {
            continue;
        }
        let mut obj = HashMap::new();
        for (h, f) in headers.iter().zip(fields.iter()) {
            obj.insert(h.clone(), tsv_cell(f));
        }
        rows.push(JsonVal::Obj(obj));
    }
    Some(JsonVal::Arr(rows))
}

pub fn universal_auto_detect(j: &JsonVal) -> Vec<Extract> {
    let arr = match jpath_val(j, "data").and_then(|v| {
        if let JsonVal::Arr(a) = v {
            Some(a)
        } else {
            None
        }
    }) {
        Some(a) => a,
        None => return vec![],
    };
    let first = match arr.first() {
        Some(JsonVal::Obj(m)) => m,
        _ => return vec![],
    };
    let has_ra = first.contains_key("ra");
    let has_dec = first.contains_key("dec");
    let has_lat = first.contains_key("lat");
    let has_lon = first.contains_key("lon");
    if has_ra && has_dec {
        let plx_key = if first.contains_key("plx") { "plx" } else { "" };
        let pmra_key = if first.contains_key("pmra") {
            "pmra"
        } else {
            ""
        };
        let pmdec_key = if first.contains_key("pmdec") {
            "pmdec"
        } else {
            ""
        };
        let rv_key = if first.contains_key("radvel") {
            "radvel"
        } else {
            ""
        };
        let dist_key = if first.contains_key("dist") {
            "dist"
        } else {
            ""
        };
        let z_key = if first.contains_key("z") { "z" } else { "" };
        let epoch_key = if first.contains_key("t") { "t" } else { "" };
        let mut fields = vec![];
        if first.contains_key("val") {
            fields.push(FieldConfig {
                key: "val".into(),
                name: "val".into(),
                band_id: None,
                tau: 0.0,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: String::new(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            });
        }
        if first.contains_key("extent") {
            fields.push(FieldConfig {
                key: "extent".into(),
                name: "extent".into(),
                band_id: None,
                tau: 0.0,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: String::new(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            });
        }
        if first.contains_key("tau") {
            fields.push(FieldConfig {
                key: "tau".into(),
                name: "tau".into(),
                band_id: None,
                tau: 0.0,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: String::new(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            });
        }
        vec![Extract::CelestialMap {
            arr_path: "data".into(),
            ra_key: "ra".into(),
            dec_key: "dec".into(),
            dist_key: dist_key.into(),
            dist_scale: None,
            plx_key: plx_key.into(),
            z_key: z_key.into(),
            pmra_key: pmra_key.into(),
            pmdec_key: pmdec_key.into(),
            rv_key: rv_key.into(),
            rv_scale: None,
            epoch_key: epoch_key.into(),
            epoch_mjd: false,
            fields,
            tau_key: String::new(),
        }]
    } else if has_lat && has_lon {
        let alt_key = if first.contains_key("alt") { "alt" } else { "" };
        let epoch_key = if first.contains_key("t") { "t" } else { "" };
        let vel_key = if first.contains_key("vel") { "vel" } else { "" };
        let trk_key = if first.contains_key("trk") { "trk" } else { "" };
        let vr_key = if first.contains_key("vr") { "vr" } else { "" };
        let mut fields = vec![];
        if first.contains_key("val") {
            fields.push(FieldConfig {
                key: "val".into(),
                name: "val".into(),
                band_id: None,
                tau: 0.0,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: String::new(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            });
        }
        if first.contains_key("extent") {
            fields.push(FieldConfig {
                key: "extent".into(),
                name: "extent".into(),
                band_id: None,
                tau: 0.0,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: String::new(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            });
        }
        vec![Extract::Map {
            arr_path: "data".into(),
            lat_key: "lat".into(),
            lon_key: "lon".into(),
            alt_key: alt_key.into(),
            epoch_key: epoch_key.into(),
            val_key: String::new(),
            alt_scale: -1.0,
            vel_key: vel_key.into(),
            vel_scale: 1.0,
            trk_key: trk_key.into(),
            vr_key: vr_key.into(),
            fields,
            lat_sign: None,
            lon_sign: None,
            epoch_scale: 1.0,
            tau_key: String::new(),
            mag_type_key: String::new(),
        }]
    } else {
        vec![]
    }
}

pub fn jcount(json: &JsonVal, path: &str) -> Option<f64> {
    if path == "." || path.is_empty() {
        if let JsonVal::Arr(arr) = json {
            return Some(arr.len() as f64);
        }
        return None;
    }
    if path.contains('.') {
        let target = jpath_val(json, path)?;
        if let JsonVal::Arr(arr) = target {
            return Some(arr.len() as f64);
        }
        return None;
    }
    match json {
        JsonVal::Obj(map) => {
            if let Some(JsonVal::Arr(arr)) = map.get(path) {
                Some(arr.len() as f64)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn jdeep_find_num(json: &JsonVal, key: &str) -> Option<f64> {
    match json {
        JsonVal::Obj(map) => {
            if let Some(v) = map.get(key)
                && let Some(n) = scalar_of(v)
            {
                return Some(n);
            }
            for v in map.values() {
                if let Some(n) = jdeep_find_num(v, key) {
                    return Some(n);
                }
            }
            None
        }
        JsonVal::Arr(arr) => {
            for v in arr {
                if let Some(n) = jdeep_find_num(v, key) {
                    return Some(n);
                }
            }
            None
        }
        _ => None,
    }
}

pub fn j2d_last_row(json: &JsonVal, col: &str) -> Option<f64> {
    if let JsonVal::Arr(arr) = json {
        if arr.len() < 2 {
            return None;
        }
        if let JsonVal::Arr(headers) = &arr[0] {
            let col_idx = headers.iter().position(|h| {
                if let JsonVal::Str(s) = h {
                    s.eq_ignore_ascii_case(col) || s.starts_with(col)
                } else {
                    false
                }
            })?;
            if let Some(JsonVal::Arr(last_row)) = arr.last() {
                return last_row.get(col_idx).and_then(scalar_of);
            }
        }
    }
    None
}

pub fn text_last_col(data: &str, col: &str) -> Option<f64> {
    if let Ok(idx) = col.parse::<usize>() {
        for line in data.lines().rev() {
            let trimmed = line.trim();
            if trimmed.is_empty()
                || trimmed.starts_with('#')
                || trimmed.chars().next().is_some_and(|c| c.is_alphabetic())
            {
                continue;
            }
            let cols = split_data_line(trimmed);
            if let Some(v) = cols.get(idx)
                && let Ok(f) = v.trim_matches('"').parse::<f64>()
            {
                return Some(f);
            }
        }
        return None;
    }
    let mut header_idx: Option<usize> = None;
    for line in data.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let stripped = (if let Some(s) = trimmed.strip_prefix('#') {
            s
        } else {
            trimmed
        })
        .trim();
        let cols = split_data_line(stripped);
        if header_idx.is_none() {
            if let Some(idx) = cols
                .iter()
                .position(|c| c.eq_ignore_ascii_case(col) || c.starts_with(col))
            {
                header_idx = Some(idx);
                break;
            }
            continue;
        }
    }
    let idx = header_idx?;
    for line in data.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.chars().next().is_some_and(|c| c.is_alphabetic())
        {
            continue;
        }
        let cols = split_data_line(trimmed);
        if let Some(v) = cols.get(idx)
            && let Ok(f) = v.trim_matches('"').parse::<f64>()
        {
            return Some(f);
        }
    }
    None
}

pub fn is_drop_key(key: &str) -> bool {
    let kl = key.to_lowercase();
    kl == "id"
        || kl == "hex"
        || kl == "flight"
        || kl == "callsign"
        || kl == "icao24"
        || kl == "origin_country"
        || kl == "evid"
        || kl == "publicid"
        || kl == "locality"
        || kl == "place"
        || kl == "region"
        || kl == "flynn_region"
        || kl == "satellite"
        || kl == "net"
        || kl == "source"
        || kl == "station"
        || kl == "name"
        || kl == "stid"
        || kl == "icao"
        || kl == "station_name"
        || kl == "country"
        || kl == "sitename"
        || kl == "variablename"
        || kl == "hypocenter"
        || kl == "code"
        || kl == "wmo"
        || kl == "wban"
        || kl == "usaf"
        || kl == "buoy_id"
        || kl == "platform"
        || kl == "sensor"
        || kl == "catalog"
        || is_time_key(key)
        || kl == "timestamp_utc"
        || kl == "observed_date"
        || kl == "generated"
        || kl == "local_date_time"
        || kl == "datetime"
        || kl == "timezone"
        || kl == "origintime"
        || kl == "obstime"
        || kl == "lastupdated"
        || kl == "begintime"
        || kl == "peaktime"
        || kl == "endtime"
        || kl == "announcedtime"
        || kl == "daynum"
        || kl == "type"
        || kl == "status"
        || kl == "alert"
        || kl == "magtype"
        || kl == "evtype"
        || kl == "auth"
        || kl == "iscancel"
        || kl == "isfinal"
        || kl == "domestictsunami"
        || kl == "issea"
        || kl == "istraining"
        || kl == "active"
        || kl == "count"
        || kl == "total"
        || kl == "number_spots"
        || kl == "station_count"
        || kl == "event_count"
        || kl == "multiplicity"
        || kl.starts_with("count_")
        || kl.starts_with("number_")
        || (kl.starts_with("n_") && kl.len() <= 5)
        || kl.ends_with("_index")
        || kl.ends_with("_scale")
        || kl.ends_with("_code")
        || kl.ends_with("_pct")
        || kl == "ssn"
        || kl == "kp_index"
        || kl == "estimated_kp"
        || kl == "kp"
        || kl == "a_running"
        || kl == "uv_index"
        || kl == "weather_code"
        || kl == "cdi"
        || kl == "mmi"
        || kl == "sig"
        || kl == "felt"
        || kl == "tsunami"
        || kl == "confidence"
        || kl == "dmin"
        || kl == "nst"
        || kl == "rms"
        || kl == "gap"
        || kl == "flare_index"
        || kl == "storm_level"
        || kl == "noaa_scale"
        || kl == "class"
        || kl == "classtype"
        || kl == "sample_size"
        || kl.ends_with("_size")
}

pub fn text_to_json(text: &str) -> Option<JsonVal> {
    let header = text.lines().find_map(|line| {
        let t = line.trim();
        if !t.starts_with('#') {
            return None;
        }
        let stripped = t.trim_start_matches('#').trim();
        if stripped.is_empty() {
            return None;
        }
        let cols: Vec<String> = stripped.split_whitespace().map(|s| s.to_string()).collect();
        if cols.len() > 5 { Some(cols) } else { None }
    })?;
    let data = text.lines().find_map(|line| {
        let t = line.trim();
        if t.starts_with('#') {
            return None;
        }
        let cols: Vec<String> = t.split_whitespace().map(|s| s.to_string()).collect();
        if cols.len() >= header.len() {
            Some(cols)
        } else {
            None
        }
    })?;
    let mut obj = HashMap::new();
    for (name, value) in header[5..].iter().zip(data[5..].iter()) {
        let lower = name.to_lowercase();
        if lower == "yy" || lower == "mm" || lower == "dd" || lower == "hh" || lower == "min" {
            continue;
        }
        if is_unit_name(&lower) || is_drop_key(&lower) {
            continue;
        }
        if let Ok(n) = value.parse::<f64>() {
            obj.insert(name.clone(), JsonVal::Num(n));
        }
    }
    if obj.is_empty() {
        None
    } else {
        Some(JsonVal::Obj(obj))
    }
}

fn tap_format(url: &str) -> Option<String> {
    let upper = url.to_ascii_uppercase();
    let pos = upper.find("FORMAT=")? + "FORMAT=".len();
    let rest = &url[pos..];
    let end = rest.find('&').unwrap_or(rest.len());
    let value = rest[..end].trim().to_ascii_lowercase();
    if value.is_empty() { None } else { Some(value) }
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn votable_attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    let pos = tag.find(&key)? + key.len();
    let rest = &tag[pos..];
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let end = rest[1..].find(quote)? + 1;
    Some(rest[1..end].to_string())
}

fn votable_cell(content: &str) -> JsonVal {
    let text = content.trim();
    if text.is_empty() {
        return JsonVal::Null;
    }
    match text.parse::<f64>() {
        Ok(v) if v.is_finite() => JsonVal::Num(v),
        _ => JsonVal::Str(xml_unescape(text)),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VotKind {
    Int,
    UInt,
    Float,
    Char,
    Unicode,
    Bool,
    Bit,
    Complex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VotShape {
    Scalar,
    Fixed(usize),
    Variable,
}

struct VotField {
    name: String,
    kind: VotKind,
    elem_bytes: usize,
    shape: VotShape,
}

struct VotCursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> VotCursor<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.pos + n > self.data.len() {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }

    fn u32be(&mut self) -> Option<u32> {
        let b = self.take(4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

fn b64_val(b: u8) -> Option<u32> {
    match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut sextets: Vec<u32> = Vec::with_capacity(input.len());
    let mut pad = 0usize;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            pad += 1;
            if pad > 2 {
                return None;
            }
            continue;
        }
        if pad > 0 {
            return None;
        }
        sextets.push(b64_val(b)?);
    }
    let n = sextets.len();
    let rem = n % 4;
    let expect_pad = if rem == 0 {
        0
    } else if rem == 2 {
        2
    } else if rem == 3 {
        1
    } else {
        return None;
    };
    if pad != expect_pad {
        return None;
    }
    let mut out = Vec::with_capacity(n / 4 * 3 + 3);
    let mut i = 0usize;
    while i + 4 <= n {
        let v0 = sextets[i];
        let v1 = sextets[i + 1];
        let v2 = sextets[i + 2];
        let v3 = sextets[i + 3];
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        out.push(((v1 << 4) | (v2 >> 2)) as u8);
        out.push(((v2 << 6) | v3) as u8);
        i += 4;
    }
    if rem == 2 {
        out.push(((sextets[i] << 2) | (sextets[i + 1] >> 4)) as u8);
    } else if rem == 3 {
        out.push(((sextets[i] << 2) | (sextets[i + 1] >> 4)) as u8);
        out.push(((sextets[i + 1] << 4) | (sextets[i + 2] >> 2)) as u8);
    }
    Some(out)
}

fn votable_field_plan(field_part: &str) -> Option<Vec<VotField>> {
    let mut fields = Vec::new();
    for chunk in field_part.split("<FIELD").skip(1) {
        let first = chunk.as_bytes()[0];
        if matches!(first, b'r' | b'R' | b's' | b'S') {
            continue;
        }
        let tag = &chunk[..chunk.find('>')?];
        let name = votable_attr(tag, "name").or_else(|| votable_attr(tag, "ID"))?;
        let datatype = votable_attr(tag, "datatype")?;
        let datatype = datatype.to_ascii_lowercase();
        let (kind, elem_bytes) = match datatype.as_str() {
            "boolean" | "logical" => (VotKind::Bool, 1),
            "bit" => (VotKind::Bit, 0),
            "unsignedbyte" => (VotKind::UInt, 1),
            "short" => (VotKind::Int, 2),
            "int" => (VotKind::Int, 4),
            "long" => (VotKind::Int, 8),
            "unsignedshort" => (VotKind::UInt, 2),
            "unsignedint" => (VotKind::UInt, 4),
            "char" => (VotKind::Char, 1),
            "unicodechar" => (VotKind::Unicode, 2),
            "float" => (VotKind::Float, 4),
            "double" => (VotKind::Float, 8),
            "floatcomplex" => (VotKind::Complex, 8),
            "doublecomplex" => (VotKind::Complex, 16),
            _ => return None,
        };
        let shape = match votable_attr(tag, "arraysize").as_deref() {
            None | Some("") => VotShape::Scalar,
            Some(a) if a.ends_with('*') => VotShape::Variable,
            Some(a) => {
                let mut total = 1usize;
                for dim in a.split('x') {
                    match dim.trim().parse::<usize>() {
                        Ok(n) if n > 0 => total = total.saturating_mul(n),
                        _ => return None,
                    }
                }
                if total == 1 {
                    VotShape::Scalar
                } else {
                    VotShape::Fixed(total)
                }
            }
        };
        fields.push(VotField {
            name: xml_unescape(&name),
            kind,
            elem_bytes,
            shape,
        });
    }
    if fields.is_empty() {
        None
    } else {
        Some(fields)
    }
}

fn votable_cell_bytes(cur: &mut VotCursor, f: &VotField) -> Option<(Vec<u8>, usize)> {
    if f.kind == VotKind::Bit {
        let nbits = match f.shape {
            VotShape::Scalar => 1,
            VotShape::Fixed(n) => n,
            VotShape::Variable => cur.u32be()? as usize,
        };
        return Some((cur.take(nbits.div_ceil(8))?.to_vec(), nbits));
    }
    let count = match f.shape {
        VotShape::Scalar => 1,
        VotShape::Fixed(n) => n,
        VotShape::Variable => cur.u32be()? as usize,
    };
    let nbytes = f.elem_bytes.saturating_mul(count);
    Some((cur.take(nbytes)?.to_vec(), count))
}

fn int_be(bytes: &[u8], n: usize) -> i64 {
    match n {
        1 => bytes[0] as i8 as i64,
        2 => i16::from_be_bytes([bytes[0], bytes[1]]) as i64,
        4 => i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64,
        _ => i64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]),
    }
}

fn uint_be(bytes: &[u8], n: usize) -> u64 {
    match n {
        1 => bytes[0] as u64,
        2 => u16::from_be_bytes([bytes[0], bytes[1]]) as u64,
        4 => u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64,
        _ => u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]),
    }
}

fn char_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

fn votable_value(f: &VotField, bytes: &[u8], count: usize) -> Option<JsonVal> {
    let scalar = matches!(f.shape, VotShape::Scalar);
    match f.kind {
        VotKind::Char => Some(JsonVal::Str(char_string(bytes))),
        VotKind::Unicode => {
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            let text = String::from_utf16_lossy(&units);
            let end = text.find('\0').unwrap_or(text.len());
            Some(JsonVal::Str(text[..end].trim().to_string()))
        }
        VotKind::Bool => {
            let vals: Vec<JsonVal> = bytes
                .iter()
                .map(|b| match b {
                    b'T' | b't' | 1 => JsonVal::Bool(true),
                    b'F' | b'f' | 0 => JsonVal::Bool(false),
                    _ => JsonVal::Null,
                })
                .collect();
            if scalar {
                match vals.first() {
                    Some(v @ JsonVal::Bool(_)) => Some(v.clone()),
                    _ => None,
                }
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
        VotKind::Bit => {
            let mut vals = Vec::with_capacity(count);
            for i in 0..count {
                let bit = (bytes[i / 8] >> (7 - i % 8)) & 1 == 1;
                vals.push(JsonVal::Bool(bit));
            }
            if scalar {
                vals.pop()
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
        VotKind::Int => {
            let mut vals = Vec::with_capacity(count);
            for chunk in bytes.chunks(f.elem_bytes).take(count) {
                vals.push(JsonVal::Num(int_be(chunk, f.elem_bytes) as f64));
            }
            if scalar {
                vals.pop()
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
        VotKind::UInt => {
            let mut vals = Vec::with_capacity(count);
            for chunk in bytes.chunks(f.elem_bytes).take(count) {
                vals.push(JsonVal::Num(uint_be(chunk, f.elem_bytes) as f64));
            }
            if scalar {
                vals.pop()
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
        VotKind::Float => {
            let mut vals = Vec::with_capacity(count);
            for chunk in bytes.chunks(f.elem_bytes).take(count) {
                let v = if f.elem_bytes == 4 {
                    f32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64
                } else {
                    f64::from_be_bytes([
                        chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6],
                        chunk[7],
                    ])
                };
                if v.is_finite() {
                    vals.push(JsonVal::Num(v));
                } else if scalar {
                    return None;
                } else {
                    vals.push(JsonVal::Null);
                }
            }
            if scalar {
                vals.pop()
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
        VotKind::Complex => {
            let half = f.elem_bytes / 2;
            let mut vals = Vec::with_capacity(count);
            for chunk in bytes.chunks(f.elem_bytes).take(count) {
                let (r, i) = (&chunk[..half], &chunk[half..]);
                let (rv, iv) = if half == 4 {
                    (
                        f32::from_be_bytes([r[0], r[1], r[2], r[3]]) as f64,
                        f32::from_be_bytes([i[0], i[1], i[2], i[3]]) as f64,
                    )
                } else {
                    (
                        f64::from_be_bytes([r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7]]),
                        f64::from_be_bytes([i[0], i[1], i[2], i[3], i[4], i[5], i[6], i[7]]),
                    )
                };
                let re = if rv.is_finite() {
                    JsonVal::Num(rv)
                } else {
                    JsonVal::Null
                };
                let im = if iv.is_finite() {
                    JsonVal::Num(iv)
                } else {
                    JsonVal::Null
                };
                vals.push(JsonVal::Arr(vec![re, im]));
            }
            if scalar {
                vals.pop()
            } else {
                Some(JsonVal::Arr(vals))
            }
        }
    }
}

fn votable_binary_rows(data: &[u8], fields: &[VotField], binary2: bool) -> Option<JsonVal> {
    let nflag = if binary2 { fields.len().div_ceil(8) } else { 0 };
    let mut rows: Vec<JsonVal> = Vec::new();
    let mut cur = VotCursor { data, pos: 0 };
    while cur.pos < cur.data.len() {
        let mut flags: Vec<u8> = Vec::with_capacity(nflag);
        if nflag > 0 {
            let Some(fb) = cur.take(nflag) else { break };
            flags.extend_from_slice(fb);
        }
        let mut map = HashMap::new();
        let mut broken = false;
        for (i, f) in fields.iter().enumerate() {
            let null = binary2 && (flags[i / 8] >> (7 - i % 8)) & 1 == 1;
            let Some((bytes, count)) = votable_cell_bytes(&mut cur, f) else {
                broken = true;
                break;
            };
            if null {
                continue;
            }
            if let Some(v) = votable_value(f, &bytes, count) {
                map.insert(f.name.clone(), v);
            }
        }
        if broken {
            break;
        }
        rows.push(JsonVal::Obj(map));
    }
    if rows.is_empty() {
        None
    } else {
        Some(JsonVal::Arr(rows))
    }
}

fn votable_binary_from_parts(data_part: &str, field_part: &str) -> Option<JsonVal> {
    let (start, end_marker, binary2) = if let Some(p) = data_part.find("<BINARY2") {
        (p, "</BINARY2>", true)
    } else {
        let p = data_part.find("<BINARY")?;
        (p, "</BINARY>", false)
    };
    let region_end = data_part[start..]
        .find(end_marker)
        .map(|p| start + p)
        .unwrap_or(data_part.len());
    let stream_pos = data_part[start..region_end].find("<STREAM")? + start;
    let after = &data_part[stream_pos..];
    let tag_end = after.find('>')?;
    let tag = &after[..tag_end];
    if tag.ends_with('/') {
        return None;
    }
    let encoding = votable_attr(tag, "encoding").map(|e| e.to_ascii_lowercase());
    if encoding.as_deref() != Some("base64") {
        return None;
    }
    let content_start = stream_pos + tag_end + 1;
    let content_end = data_part[content_start..region_end]
        .find("</STREAM>")
        .map(|p| content_start + p)
        .unwrap_or(region_end);
    let bytes = base64_decode(&data_part[content_start..content_end])?;
    if bytes.is_empty() {
        return None;
    }
    let fields = votable_field_plan(field_part)?;
    votable_binary_rows(&bytes, &fields, binary2)
}

pub fn votable_to_json(body: &str) -> Option<JsonVal> {
    if !body.contains("<VOTABLE") {
        return None;
    }
    let data_pos = body.find("<DATA")?;
    let (field_part, data_part) = body.split_at(data_pos);
    let mut names: Vec<String> = Vec::new();
    for chunk in field_part.split("<FIELD").skip(1) {
        let tag = match chunk.find('>') {
            Some(p) => &chunk[..p],
            None => continue,
        };
        if let Some(n) = votable_attr(tag, "name").or_else(|| votable_attr(tag, "ID")) {
            names.push(xml_unescape(&n));
        }
    }
    if names.is_empty() {
        return None;
    }
    let Some(tab_start) = data_part.find("<TABLEDATA") else {
        return votable_binary_from_parts(data_part, field_part);
    };
    let table = &data_part[tab_start..];
    let mut rows: Vec<JsonVal> = Vec::new();
    for tr in table.split("<TR").skip(1) {
        let row_body = match tr.find('>') {
            Some(p) => &tr[p + 1..],
            None => continue,
        };
        let row_body = match row_body.find("</TR>") {
            Some(p) => &row_body[..p],
            None => row_body,
        };
        let mut obj = HashMap::new();
        for (i, cell) in row_body.split("<TD").skip(1).enumerate() {
            if i >= names.len() {
                break;
            }
            let val = if cell.starts_with('/') {
                JsonVal::Null
            } else {
                match cell.find('>') {
                    Some(p) => {
                        let after = &cell[p + 1..];
                        let content = match after.find("</TD>") {
                            Some(e) => &after[..e],
                            None => after,
                        };
                        votable_cell(content)
                    }
                    None => JsonVal::Null,
                }
            };
            obj.insert(names[i].clone(), val);
        }
        if !obj.is_empty() {
            rows.push(JsonVal::Obj(obj));
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(JsonVal::Arr(rows))
    }
}

pub fn tap_to_json(val: &JsonVal) -> Option<JsonVal> {
    let obj = match val {
        JsonVal::Obj(m) => m,
        _ => return None,
    };
    let data = match obj.get("data") {
        Some(JsonVal::Arr(a)) => a,
        _ => return None,
    };
    let meta = obj
        .get("metadata")
        .or_else(|| obj.get("columns"))
        .or_else(|| obj.get("parameters"));
    let Some(JsonVal::Arr(cols)) = meta else {
        return None;
    };
    let mut names: Vec<String> = Vec::new();
    for c in cols {
        if let JsonVal::Obj(mo) = c
            && let Some(JsonVal::Str(name)) = mo.get("name")
        {
            names.push(name.clone());
        }
    }
    if names.is_empty() {
        return None;
    }
    let mut rows: Vec<JsonVal> = Vec::new();
    for d in data {
        if let JsonVal::Arr(row) = d {
            let mut row_map = HashMap::new();
            for (name, cell) in names.iter().zip(row.iter()) {
                row_map.insert(name.clone(), cell.clone());
            }
            rows.push(JsonVal::Obj(row_map));
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(JsonVal::Arr(rows))
    }
}

pub fn tap_body_to_json(url: &str, body: &str) -> Option<JsonVal> {
    match tap_format(url).as_deref() {
        Some(v) if v.starts_with("votable") => votable_to_json(body),
        Some("csv") => csv_to_json(body),
        Some(v) if v.starts_with("json") => parse_json(body).and_then(|j| tap_to_json(&j)),
        _ => {
            let trimmed = body.trim_start_matches('\u{feff}').trim_start();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                parse_json(body).and_then(|j| tap_to_json(&j))
            } else if body.contains("<VOTABLE") {
                votable_to_json(body)
            } else {
                None
            }
        }
    }
}

fn find_ci(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let hb = hay.as_bytes();
    let nb = needle.as_bytes();
    if nb.is_empty() || from > hb.len().saturating_sub(nb.len()) {
        return None;
    }
    (from..=hb.len() - nb.len()).find(|&i| {
        hb[i..i + nb.len()]
            .iter()
            .zip(nb)
            .all(|(a, b)| a.to_ascii_lowercase() == *b)
    })
}

fn split_ci<'a>(hay: &'a str, needle: &str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut rest = hay;
    while let Some(pos) = find_ci(rest, needle, 0) {
        out.push(&rest[..pos]);
        rest = &rest[pos + needle.len()..];
    }
    out.push(rest);
    out
}

fn html_cell_text(content: &str) -> String {
    let mut text = String::new();
    let mut i = 0usize;
    let bytes = content.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            match content[i..].find('>') {
                Some(end) => {
                    let tag = &content[i + 1..i + end];
                    if tag.trim_end_matches('/').trim().eq_ignore_ascii_case("br") {
                        text.push('\n');
                    }
                    i += end + 1;
                }
                None => {
                    text.push_str(&content[i..]);
                    break;
                }
            }
        } else {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                i += 1;
            }
            text.push_str(&content[start..i]);
        }
    }
    text.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn html_header_key(text: &str) -> Option<String> {
    let mut key = String::new();
    let mut underscore = true;
    for c in xml_unescape(text).chars() {
        let mapped = if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '_'
        };
        if mapped == '_' {
            if !underscore {
                key.push('_');
                underscore = true;
            }
        } else {
            underscore = false;
            key.push(mapped);
        }
    }
    while key.ends_with('_') {
        key.pop();
    }
    if key.is_empty() { None } else { Some(key) }
}

fn html_table_rows(table: &str) -> Option<JsonVal> {
    let mut names: Vec<String> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for chunk in split_ci(table, "<th").into_iter().skip(1) {
        let th_body = match chunk.find('>') {
            Some(p) => &chunk[p + 1..],
            None => continue,
        };
        let content = match find_ci(th_body, "</th", 0) {
            Some(e) => &th_body[..e],
            None => th_body,
        };
        let Some(base) = html_header_key(&html_cell_text(content)) else {
            continue;
        };
        let n = seen.entry(base.clone()).or_insert(0);
        *n += 1;
        names.push(if *n == 1 {
            base
        } else {
            format!("{base}_{}", *n)
        });
    }
    if names.is_empty() {
        return None;
    }
    let mut rows: Vec<JsonVal> = Vec::new();
    for tr in split_ci(table, "<tr").into_iter().skip(1) {
        let row_body = match tr.find('>') {
            Some(p) => &tr[p + 1..],
            None => continue,
        };
        let row_body = match find_ci(row_body, "</tr", 0) {
            Some(p) => &row_body[..p],
            None => row_body,
        };
        let mut obj = HashMap::new();
        for (i, cell) in split_ci(row_body, "<td").into_iter().skip(1).enumerate() {
            if i >= names.len() {
                break;
            }
            let val = if cell.starts_with('/') {
                JsonVal::Null
            } else {
                match cell.find('>') {
                    Some(p) => {
                        let after = &cell[p + 1..];
                        let content = match find_ci(after, "</td", 0) {
                            Some(e) => &after[..e],
                            None => after,
                        };
                        votable_cell(&html_cell_text(content))
                    }
                    None => JsonVal::Null,
                }
            };
            obj.insert(names[i].clone(), val);
        }
        if !obj.is_empty() {
            rows.push(JsonVal::Obj(obj));
        }
    }
    if rows.is_empty() {
        None
    } else {
        Some(JsonVal::Arr(rows))
    }
}

pub fn html_to_json(body: &str) -> Option<JsonVal> {
    let mut search_from = 0usize;
    while let Some(table_pos) = find_ci(body, "<table", search_from) {
        let table_body = &body[table_pos + "<table".len()..];
        let Some(table_end) = find_ci(table_body, "</table", 0) else {
            break;
        };
        let table = &table_body[..table_end];
        if let Some(rows) = html_table_rows(table) {
            return Some(rows);
        }
        search_from = table_pos + "<table".len() + table_end + "</table".len();
    }
    None
}

pub fn tdb_to_jd(tdb_secs: f64) -> f64 {
    tdb_secs / 86400.0 + J2000_EPOCH
}

pub fn flatten_geojson_coords(val: &[JsonVal]) -> Vec<(f64, f64, Option<f64>)> {
    if let Some(JsonVal::Num(_)) = val.first() {
        if val.len() >= 2
            && let (Some(lon), Some(lat)) = (scalar_of(&val[0]), scalar_of(&val[1]))
        {
            let z = if val.len() >= 3 {
                scalar_of(&val[2])
            } else {
                None
            };
            return vec![(lon, lat, z)];
        }
        return Vec::new();
    }
    let mut result = Vec::new();
    for v in val {
        if let JsonVal::Arr(inner) = v {
            result.extend(flatten_geojson_coords(inner));
        }
    }
    result
}

pub fn split_data_line(line: &str) -> Vec<&str> {
    if line.contains('|') && line.split('|').count() > 2 {
        line.split('|')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    } else if line.contains('\t') && line.split('\t').count() > 2 {
        line.split('\t')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    } else if line.contains(';') {
        line.split(';')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    } else if line.contains(',') && line.split(',').count() > 2 {
        line.split(',')
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        line.split_whitespace().collect()
    }
}

pub enum ExtractResult {
    Measurements(Vec<(Channel, FieldConfig)>),
    WithEphemeris(Vec<(Channel, FieldConfig)>, Box<BodyEphemeris>),
}

const FITS_GCOUNT_DEFAULT: usize = 1;
const FITS_PCOUNT_DEFAULT: usize = 0;

fn fits_data_bytes(header: &crate::archivar::fits::FitsHeader) -> Option<usize> {
    let bitpix = header.int("BITPIX")?.unsigned_abs() as usize;
    let naxis = header.int("NAXIS")? as usize;
    let mut axes = if naxis == 0 { 0usize } else { 1usize };
    for i in 1..=naxis {
        axes *= header.int(&format!("NAXIS{i}"))? as usize;
    }
    let gcount = match header.int("GCOUNT") {
        Some(v) => v as usize,
        None => FITS_GCOUNT_DEFAULT,
    };
    let pcount = match header.int("PCOUNT") {
        Some(v) => v as usize,
        None => FITS_PCOUNT_DEFAULT,
    };
    Some((bitpix / 8) * axes * gcount + pcount)
}

fn tar_gz_yaml_rows(text: &str) -> Option<Vec<JsonVal>> {
    let (prolog, data) = text.split_once("# End of YAML header")?;
    let mut names: Vec<String> = Vec::new();
    let mut in_variables = false;
    let mut var_indent: Option<usize> = None;
    for line in prolog.lines() {
        let trimmed = line.trim_start();
        if !in_variables {
            if trimmed.starts_with("variables:") {
                in_variables = true;
            }
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        let indent = line.len() - trimmed.len();
        if *var_indent.get_or_insert(indent) != indent {
            continue;
        }
        let name = rest.trim_end().trim_end_matches(':');
        if name.is_empty() || name.contains(char::is_whitespace) {
            continue;
        }
        names.push(name.to_string());
    }
    if names.is_empty() {
        return None;
    }
    let mut rows = Vec::new();
    for line in data.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < names.len() {
            continue;
        }
        let mut row = HashMap::new();
        for (name, token) in names.iter().zip(cols.iter()) {
            match token.parse::<f64>() {
                Ok(n) => row.insert(name.clone(), JsonVal::Num(n)),
                Err(_) => row.insert(name.clone(), JsonVal::Str((*token).to_string())),
            };
        }
        rows.push(JsonVal::Obj(row));
    }
    Some(rows)
}

fn tar_gz_yaml_member_key(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    let stem = base
        .strip_suffix(".txt")
        .or_else(|| base.strip_suffix(".rpt"))
        .unwrap_or(base);
    stem.split('_').next().unwrap_or(stem).to_string()
}

fn tar_gz_yaml_to_json(path: &str, wanted: &[String]) -> Option<JsonVal> {
    let file = std::fs::File::open(path).ok()?;
    let mut out: HashMap<String, JsonVal> = HashMap::new();
    let want = |name: &str| {
        if !name.ends_with(".txt") {
            return false;
        }
        let key = tar_gz_yaml_member_key(name);
        wanted.is_empty() || wanted.iter().any(|w| w == &key)
    };
    let scanned = crate::archivar::inflate::gunzip_tar_members(file, want, |name, data| {
        let key = tar_gz_yaml_member_key(name);
        if out.contains_key(&key) {
            return;
        }
        let text = String::from_utf8_lossy(data);
        let Some(rows) = tar_gz_yaml_rows(&text) else {
            return;
        };
        out.insert(key, JsonVal::Arr(rows));
    });
    if scanned.is_err() {
        return None;
    }
    if out.is_empty() {
        None
    } else {
        Some(JsonVal::Obj(out))
    }
}

fn fits_to_json(buf: &[u8]) -> Option<JsonVal> {
    let mut off = 0usize;
    for _ in 0..8 {
        let (header, data_start) = crate::archivar::fits::FitsHeader::parse(buf, off)?;
        if header.value("XTENSION") == Some("'BINTABLE'") {
            let (table, _next) = crate::archivar::fits::FitsTable::parse(buf, off)?;
            let mut rows = Vec::with_capacity(table.n_rows);
            for r in 0..table.n_rows {
                let mut obj = HashMap::new();
                for col in &table.columns {
                    if col.name.is_empty() {
                        continue;
                    }
                    let val = if col.code == 'A' {
                        table
                            .cell_str(buf, r, col)
                            .map(|s| JsonVal::Str(s.to_string()))
                    } else {
                        table.cell_f64(buf, r, col).map(JsonVal::Num)
                    };
                    if let Some(v) = val {
                        obj.insert(col.name.clone(), v);
                    }
                }
                rows.push(JsonVal::Obj(obj));
            }
            return Some(JsonVal::Arr(rows));
        }
        let data_bytes = fits_data_bytes(&header)?;
        let aligned = (data_start + data_bytes).div_ceil(2880) * 2880;
        if aligned <= off || aligned >= buf.len() {
            break;
        }
        off = aligned;
    }
    fits_image_bands_to_json(buf, "")
}

fn fits_image_bands_to_json(buf: &[u8], member: &str) -> Option<JsonVal> {
    let mut off = 0usize;
    let mut rows: Vec<JsonVal> = Vec::new();
    for _ in 0..32 {
        let Some((header, _)) = crate::archivar::fits::FitsHeader::parse(buf, off) else {
            break;
        };
        if header.value("XTENSION") == Some("'BINTABLE'") {
            let Some((_, next)) = crate::archivar::fits::FitsTable::parse(buf, off) else {
                break;
            };
            if next <= off || next >= buf.len() {
                break;
            }
            off = next;
            continue;
        }
        let Some((img, next)) = crate::archivar::fits::FitsImage::parse(buf, off) else {
            break;
        };
        let unit = header
            .str_unescaped("BUNIT")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        for b in 0..img.dims[2] {
            let mut sum = 0.0f64;
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            let mut count = 0usize;
            for y in 0..img.dims[1] {
                for x in 0..img.dims[0] {
                    if let Some(v) = img.value_f64(buf, [x, y, b]).filter(|v| v.is_finite()) {
                        sum += v;
                        if v < min {
                            min = v;
                        }
                        if v > max {
                            max = v;
                        }
                        count += 1;
                    }
                }
            }
            if count == 0 {
                continue;
            }
            let band = match (&unit, img.dims[2]) {
                (Some(u), 1) => u.clone(),
                _ => format!("plane_{b}"),
            };
            let mut obj = HashMap::new();
            obj.insert("file".to_string(), JsonVal::Str(member.to_string()));
            obj.insert("band".to_string(), JsonVal::Str(band));
            obj.insert("mean".to_string(), JsonVal::Num(sum / count as f64));
            obj.insert("min".to_string(), JsonVal::Num(min));
            obj.insert("max".to_string(), JsonVal::Num(max));
            obj.insert("npix".to_string(), JsonVal::Num(count as f64));
            rows.push(JsonVal::Obj(obj));
        }
        if next <= off || next >= buf.len() {
            break;
        }
        off = next;
    }
    if rows.is_empty() {
        None
    } else {
        Some(JsonVal::Arr(rows))
    }
}

fn tar_fits_member_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    for ext in [".fits", ".fit", ".fts"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            return name[..stem.len()].to_string();
        }
    }
    name.to_string()
}

fn tar_fits_bytes_to_json(tar: &[u8], wanted: &[String]) -> Option<JsonVal> {
    let members = crate::archivar::inflate::tar_members(tar)?;
    let mut out: HashMap<String, JsonVal> = HashMap::new();
    for m in members {
        let key = tar_fits_member_key(&m.name);
        if !wanted.is_empty() && !wanted.iter().any(|w| w == &key) {
            continue;
        }
        if out.contains_key(&key) {
            continue;
        }
        let Some(data) = tar.get(m.start..m.end) else {
            continue;
        };
        let json = fits_to_json(data).or_else(|| fits_image_bands_to_json(data, &m.name));
        if let Some(j) = json {
            out.insert(key, j);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(JsonVal::Obj(out))
    }
}

fn tar_fits_to_json(path: &str, wanted: &[String]) -> Option<JsonVal> {
    let tar = std::fs::read(path).ok()?;
    tar_fits_bytes_to_json(&tar, wanted)
}

fn camera_angles_to_json(path: &str) -> Option<JsonVal> {
    let text = std::fs::read_to_string(path).ok()?;
    camera_angles_frames_to_json(&text)
}

fn camera_angles_frames_to_json(text: &str) -> Option<JsonVal> {
    let frames = crate::archivar::camera_angles::parse_camera_angles(text);
    if frames.is_empty() {
        return None;
    }
    let rows: Vec<JsonVal> = frames
        .iter()
        .map(|f| {
            let mut o = HashMap::new();
            o.insert("jd".to_string(), JsonVal::Num(f.jd));
            o.insert("fds".to_string(), JsonVal::Str(f.fds.clone()));
            o.insert("sx".to_string(), JsonVal::Num(f.sx));
            o.insert("sy".to_string(), JsonVal::Num(f.sy));
            o.insert("sz".to_string(), JsonVal::Num(f.sz));
            o.insert("c1".to_string(), JsonVal::Num(f.c1));
            o.insert("c2".to_string(), JsonVal::Num(f.c2));
            o.insert("c3".to_string(), JsonVal::Num(f.c3));
            JsonVal::Obj(o)
        })
        .collect();
    Some(JsonVal::Arr(rows))
}

fn field_tau(src: &SourceConfig, key: &str, body: &str) -> Option<f64> {
    if let Some(secs) = derive_ttl(&src.url, body, &HashMap::new()) {
        return Some(secs as f64);
    }
    if let Some(tau) = src.extracts.iter().find_map(|ext| match ext {
        Extract::Field(fc) if fc.key == key && fc.tau.is_finite() && fc.tau > 0.0 => Some(fc.tau),
        _ => None,
    }) {
        return Some(tau);
    }
    let (_, _, tau) = probe_classify(key);
    if tau.is_finite() && tau > 0.0 {
        Some(tau)
    } else {
        None
    }
}

fn blinkverse_frb_channels(
    table: &blinkverse::Table,
    fields: &[FieldConfig],
    epoch: f64,
) -> Vec<(Channel, FieldConfig)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let ra_col = blinkverse::column_index(&table.names, blinkverse::RA_NAMES);
    let dec_col = blinkverse::column_index(&table.names, blinkverse::DEC_NAMES);
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    for row in &table.rows {
        let position = match (ra_col, dec_col) {
            (Some(ri), Some(di)) => match (
                row.get(ri).copied().flatten(),
                row.get(di).copied().flatten(),
            ) {
                (Some(ra), Some(dec)) => {
                    let (sa, ca) = ra.to_radians().sin_cos();
                    let (sd, cd) = dec.to_radians().sin_cos();
                    Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    }
                }
                _ => Position::Source,
            },
            _ => Position::Source,
        };
        for (j, name) in table.names.iter().enumerate() {
            if Some(j) == ra_col || Some(j) == dec_col {
                continue;
            }
            let Some(fc) = fields.iter().find(|fc| fc.name == *name || fc.key == *name) else {
                continue;
            };
            let Some(value) = row.get(j).copied().flatten() else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: position.clone(),
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    channels
}

fn alerce_ztf_channels(
    table: &alerce_ztf::Table,
    fields: &[FieldConfig],
    lsk: &LeapSeconds,
) -> Vec<(Channel, FieldConfig)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let ra_col = alerce_ztf::column_index(&table.names, alerce_ztf::RA_NAMES);
    let dec_col = alerce_ztf::column_index(&table.names, alerce_ztf::DEC_NAMES);
    let mjd_col = alerce_ztf::column_index(&table.names, alerce_ztf::MJD_NAMES);
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    for row in &table.rows {
        let Some(mjd) = mjd_col.and_then(|i| row.get(i).copied().flatten()) else {
            continue;
        };
        let Some(epoch) = alerce_ztf::mjd_to_tdb(mjd, lsk) else {
            continue;
        };
        let position = match (ra_col, dec_col) {
            (Some(ri), Some(di)) => match (
                row.get(ri).copied().flatten(),
                row.get(di).copied().flatten(),
            ) {
                (Some(ra), Some(dec)) if ra.is_finite() && dec.is_finite() => {
                    let (sa, ca) = ra.to_radians().sin_cos();
                    let (sd, cd) = dec.to_radians().sin_cos();
                    Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    }
                }
                _ => Position::Source,
            },
            _ => Position::Source,
        };
        for (j, name) in table.names.iter().enumerate() {
            if Some(j) == ra_col || Some(j) == dec_col || Some(j) == mjd_col {
                continue;
            }
            let Some(field_name) = alerce_ztf::field_name_for_column(name) else {
                continue;
            };
            let Some(fc) = fields
                .iter()
                .find(|fc| fc.name == field_name || fc.key == field_name)
            else {
                continue;
            };
            let Some(value) = row.get(j).copied().flatten() else {
                continue;
            };
            if !value.is_finite() {
                continue;
            }
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: position.clone(),
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    channels
}

fn lamost_channels(
    table: &lamost::Table,
    fields: &[FieldConfig],
    epoch: f64,
) -> Vec<(Channel, FieldConfig)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let ra_col = lamost::column_index(&table.names, lamost::RA_NAMES);
    let dec_col = lamost::column_index(&table.names, lamost::DEC_NAMES);
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    for row in &table.rows {
        let position = match (ra_col, dec_col) {
            (Some(ri), Some(di)) => match (
                row.get(ri).copied().flatten(),
                row.get(di).copied().flatten(),
            ) {
                (Some(ra), Some(dec)) => {
                    let (sa, ca) = ra.to_radians().sin_cos();
                    let (sd, cd) = dec.to_radians().sin_cos();
                    Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    }
                }
                _ => Position::Source,
            },
            _ => Position::Source,
        };
        for (j, name) in table.names.iter().enumerate() {
            if Some(j) == ra_col || Some(j) == dec_col {
                continue;
            }
            let Some(fc) = fields.iter().find(|fc| fc.name == *name || fc.key == *name) else {
                continue;
            };
            let Some(value) = row.get(j).copied().flatten() else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: position.clone(),
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    channels
}

fn osc_channels(
    table: &osc::Table,
    fields: &[FieldConfig],
    epoch: f64,
) -> Vec<(Channel, FieldConfig)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let ra_col = osc::column_index(&table.names, osc::RA_NAMES);
    let dec_col = osc::column_index(&table.names, osc::DEC_NAMES);
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    for row in &table.rows {
        let position = match (ra_col, dec_col) {
            (Some(ri), Some(di)) => match (
                row.get(ri).copied().flatten(),
                row.get(di).copied().flatten(),
            ) {
                (Some(ra), Some(dec)) => {
                    let (sa, ca) = ra.to_radians().sin_cos();
                    let (sd, cd) = dec.to_radians().sin_cos();
                    Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    }
                }
                _ => Position::Source,
            },
            _ => Position::Source,
        };
        for (j, name) in table.names.iter().enumerate() {
            if Some(j) == ra_col || Some(j) == dec_col {
                continue;
            }
            let Some(fc) = fields.iter().find(|fc| fc.name == *name || fc.key == *name) else {
                continue;
            };
            let Some(value) = row.get(j).copied().flatten() else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: position.clone(),
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    channels
}

fn entsoe_tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut search = 0usize;
    while let Some(rel) = xml[search..].find(&open) {
        let at = search + rel;
        let after = &xml[at + open.len()..];
        match after.chars().next() {
            Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') => {}
            _ => {
                search = at + 1;
                continue;
            }
        }
        let gt = xml[at..].find('>')?;
        let text_start = at + gt + 1;
        let lt = xml[text_start..].find('<')?;
        let text = xml[text_start..text_start + lt].trim();
        if text.is_empty() {
            return None;
        }
        return Some(text.to_string());
    }
    None
}

fn entsoe_time_series_blocks(xml: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = xml[search..].find("<TimeSeries") {
        let start = search + rel;
        let after = &xml[start + "<TimeSeries".len()..];
        match after.chars().next() {
            Some('>') | Some(' ') | Some('\t') | Some('\n') | Some('\r') | Some('/') => {}
            _ => {
                search = start + 1;
                continue;
            }
        }
        let Some(rel_end) = xml[start..].find("</TimeSeries>") else {
            break;
        };
        let end = start + rel_end + "</TimeSeries>".len();
        out.push(&xml[start..end]);
        search = end;
    }
    out
}

fn entsoe_parse_datetime(date: &str, time: &str) -> Option<f64> {
    let mut parts = date.trim().split('-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<i64>().ok()?;
    let day = parts.next()?.parse::<i64>().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let t = time.trim().trim_end_matches('Z');
    let mut tp = t.split(':');
    let hour = tp.next()?.parse::<i64>().ok()?;
    let minute = tp.next().unwrap_or("0").parse::<i64>().ok()?;
    let second = tp.next().unwrap_or("0").parse::<i64>().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
        return None;
    }
    let days = crate::lsk::days_from_civil(year, month, day)?;
    Some(days as f64 * 86400.0 + hour as f64 * 3600.0 + minute as f64 * 60.0 + second as f64)
}

fn entsoe_business_code(block: &str) -> u8 {
    match entsoe_tag_text(block, "businessType").as_deref() {
        Some("A53") => 1,
        Some("A54") => 2,
        _ => 3,
    }
}

fn entsoe_records(xml: &str) -> Vec<(f64, f64, u8, Option<f64>, String)> {
    let mut out = Vec::new();
    for block in entsoe_time_series_blocks(xml) {
        let Some(area) = entsoe_tag_text(block, "biddingZone_Domain.mRID") else {
            continue;
        };
        let (Some(start_date), Some(start_time)) = (
            entsoe_tag_text(block, "start_DateAndOrTime.date"),
            entsoe_tag_text(block, "start_DateAndOrTime.time"),
        ) else {
            continue;
        };
        let (Some(end_date), Some(end_time)) = (
            entsoe_tag_text(block, "end_DateAndOrTime.date"),
            entsoe_tag_text(block, "end_DateAndOrTime.time"),
        ) else {
            continue;
        };
        let (Some(start), Some(end)) = (
            entsoe_parse_datetime(&start_date, &start_time),
            entsoe_parse_datetime(&end_date, &end_time),
        ) else {
            continue;
        };
        let quantity = entsoe_tag_text(block, "quantity")
            .and_then(|t| t.parse::<f64>().ok())
            .filter(|v| v.is_finite());
        out.push((start, end, entsoe_business_code(block), quantity, area));
    }
    out
}

fn heasarc_w3browse_channels(
    table: &heasarc_w3browse::Table,
    fields: &[FieldConfig],
    epoch: f64,
) -> Vec<(Channel, FieldConfig)> {
    if fields.is_empty() {
        return Vec::new();
    }
    let ra_col = heasarc_w3browse::column_index(&table.names, heasarc_w3browse::RA_NAMES);
    let dec_col = heasarc_w3browse::column_index(&table.names, heasarc_w3browse::DEC_NAMES);
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    for row in &table.rows {
        let position = match (ra_col, dec_col) {
            (Some(ri), Some(di)) => match (row.get(ri).copied(), row.get(di).copied()) {
                (Some(ra), Some(dec)) => {
                    let (sa, ca) = ra.to_radians().sin_cos();
                    let (sd, cd) = dec.to_radians().sin_cos();
                    Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    }
                }
                _ => Position::Source,
            },
            _ => Position::Source,
        };
        for (j, name) in table.names.iter().enumerate() {
            if Some(j) == ra_col || Some(j) == dec_col {
                continue;
            }
            let Some(fc) = fields.iter().find(|fc| fc.name == *name || fc.key == *name) else {
                continue;
            };
            let Some(value) = row.get(j).copied() else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value,
                    position: position.clone(),
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
    }
    channels
}

fn hapi_size_elements(size: &JsonVal) -> Option<usize> {
    let JsonVal::Arr(a) = size else {
        return None;
    };
    let first = scalar_of(a.first()?)?;
    if first.is_finite() && first >= 0.0 {
        Some(first as usize)
    } else {
        None
    }
}

fn hapi_family_field<'a>(extracts: &'a [Extract], name: &str) -> Option<&'a FieldConfig> {
    extracts.iter().find_map(|ext| match ext {
        Extract::Field(fc) if fc.name == name && fc.tau > 0.0 => Some(fc),
        _ => None,
    })
}

fn hapi_level_key(fc: &FieldConfig, level: usize) -> String {
    if fc.key.contains("<i>") {
        fc.key.replace("<i>", &level.to_string())
    } else {
        format!("{}_{}", fc.key, level)
    }
}

fn hapi_feed_level(row: &[JsonVal], idx: Option<usize>, level: usize) -> Option<f64> {
    let cell = row.get(idx?)?;
    match cell {
        JsonVal::Arr(a) => a.get(level).and_then(scalar_of),
        other => scalar_of(other),
    }
}

fn hapi_surface_position(
    row: &[JsonVal],
    lat_idx: Option<usize>,
    lon_idx: Option<usize>,
    alt_idx: Option<usize>,
    level: usize,
    body_name: &str,
) -> Position {
    let lat = hapi_feed_level(row, lat_idx, level);
    let lon = hapi_feed_level(row, lon_idx, level);
    let alt = hapi_feed_level(row, alt_idx, level).map(|a| a * 1000.0);
    match (lat, lon, alt) {
        (Some(lat), Some(lon), Some(alt)) => Position::Surface {
            body_name: body_name.to_string(),
            lat,
            lon,
            alt,
        },
        _ => Position::Source,
    }
}

struct HapiRowCtx<'a> {
    col: &'a HashMap<String, usize>,
    fill_of: &'a HashMap<String, f64>,
    size_of: &'a HashMap<String, usize>,
    lat_idx: Option<usize>,
    lon_idx: Option<usize>,
    alt_idx: Option<usize>,
    body_name: &'a str,
}

fn hapi_emit_row(
    row: &[JsonVal],
    pairs: &[(String, String)],
    extracts: &[Extract],
    ctx: &HapiRowCtx,
    epoch: f64,
    channels: &mut Vec<(Channel, FieldConfig)>,
) {
    for (param, name) in pairs {
        if name.starts_with("@") {
            continue;
        }
        if let Some(base) = param.strip_suffix(".<i>") {
            let Some(&idx) = ctx.col.get(base) else {
                continue;
            };
            let Some(&size) = ctx.size_of.get(base) else {
                continue;
            };
            let Some(fc) = hapi_family_field(extracts, name) else {
                continue;
            };
            let fill = ctx.fill_of.get(base).copied();
            for i in 0..size {
                let Some(JsonVal::Arr(a)) = row.get(idx) else {
                    break;
                };
                let Some(val) = a.get(i).and_then(scalar_of) else {
                    continue;
                };
                if fill.is_some_and(|f| val == f) {
                    continue;
                }
                let key_i = hapi_level_key(fc, i);
                let mut eff_fc = fc.clone();
                eff_fc.key = key_i.clone();
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: hapi_surface_position(
                            row,
                            ctx.lat_idx,
                            ctx.lon_idx,
                            ctx.alt_idx,
                            i,
                            ctx.body_name,
                        ),
                        name: key_i,
                        value: val,
                    },
                    eff_fc,
                ));
            }
            continue;
        }
        let (base, comp) = match param.rfind(".") {
            Some(dot) if param[dot + 1..].chars().all(|c| c.is_ascii_digit()) => {
                (&param[..dot], param[dot + 1..].parse::<usize>().ok())
            }
            _ => (param.as_str(), None),
        };
        let Some(&idx) = ctx.col.get(base) else {
            continue;
        };
        let v = match comp {
            Some(i) => row.get(idx).and_then(|cell| {
                if let JsonVal::Arr(a) = cell {
                    a.get(i).and_then(scalar_of)
                } else {
                    None
                }
            }),
            None => row.get(idx).and_then(scalar_of),
        };
        let Some(val) = v else {
            continue;
        };
        if ctx.fill_of.get(base).is_some_and(|&f| val == f) {
            continue;
        }
        let Some(fc) = hapi_family_field(extracts, name) else {
            continue;
        };
        channels.push((
            Channel {
                z: 0.0,
                freq: 0.0,
                bin_width: 0.0,
                epoch,
                station_code: None,
                position: hapi_surface_position(
                    row,
                    ctx.lat_idx,
                    ctx.lon_idx,
                    ctx.alt_idx,
                    0,
                    ctx.body_name,
                ),
                name: name.clone(),
                value: val,
            },
            fc.clone(),
        ));
    }
}

fn extract_raw(src: &SourceConfig, body: &str, now: f64, lsk: &LeapSeconds) -> ExtractResult {
    if src.format == "ephemeris_binary"
        || matches!(
            src.format.as_str(),
            "ephemeris_inpop"
                | "ephemeris_epm"
                | "ephemeris_de440"
                | "ephemeris_de442"
                | "ephemeris_noe4"
        )
    {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let name = src.body.as_deref().unwrap_or("");
        if let Some(eph) = parse_exact_ephemeris_named(&buf, name) {
            return ExtractResult::WithEphemeris(vec![], Box::new(eph));
        }
        return ExtractResult::Measurements(vec![]);
    }
    if src.format == "pds3_fixed_width" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(series) = series_named("pds3_fixed_width", &buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for row in &series.rows {
            let name = match series.names.get(row.comp as usize) {
                Some(n) => n,
                None => continue,
            };
            let Some(fc) = src.extracts.iter().find_map(|e| match e {
                Extract::Field(fc) if fc.key == *name || fc.name == *name => Some(fc),
                _ => None,
            }) else {
                continue;
            };
            let Some(epoch) = lsk.unix_to_tdb(row.t) else {
                continue;
            };
            channels.push((
                Channel {
                    name: fc.name.clone(),
                    value: row.value,
                    position: Position::Source,
                    epoch,
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    station_code: None,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "ae_ua" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let rows = match crate::archivar::ae_ua::parse_bin(&buf) {
            Some(rows) => rows,
            None => match crate::archivar::ae_ua::parse(&String::from_utf8_lossy(&buf)) {
                Some(day) => crate::archivar::ae_ua::samples(&day),
                None => return ExtractResult::Measurements(vec![]),
            },
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for row in rows {
            let pairs = [
                (row.ua_wind, "ae_e_nate_wind_ua_ms"),
                (row.vertical, "ae_e_nate_wind_vertical_ms"),
                (row.temperature, "ae_e_nate_temperature_k"),
            ];
            for (value, name) in pairs {
                let Some(v) = value else {
                    continue;
                };
                let Some(fc) = src.extracts.iter().find_map(|e| match e {
                    Extract::Field(fc) if fc.name == name => Some(fc),
                    _ => None,
                }) else {
                    continue;
                };
                let Some(epoch) = lsk.unix_to_tdb(row.t_unix) else {
                    continue;
                };
                channels.push((
                    Channel {
                        name: fc.name.clone(),
                        value: v,
                        position: Position::Source,
                        epoch,
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        station_code: None,
                    },
                    fc.clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "orbit_bin" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        if let Some(records) = crate::wind_orbit::parse_bin(&buf) {
            let rec = std::sync::Arc::new(crate::wind_orbit::orbit_rec(&records));
            return ExtractResult::WithEphemeris(
                vec![],
                Box::new(BodyEphemeris {
                    exact: None,
                    props: None,
                    medium: None,
                    orbit: Some(rec),
                }),
            );
        }
        return ExtractResult::Measurements(vec![]);
    }
    if src.format == "sky1" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(rows) = crate::skymap::parse_header(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        let mut off = crate::skymap::HEADER_LEN;
        for _ in 0..rows {
            let Some(rec) = buf
                .get(off..off + crate::skymap::REC_BYTES)
                .and_then(crate::skymap::decode_rec)
            else {
                return ExtractResult::Measurements(vec![]);
            };
            off += crate::skymap::REC_BYTES;
            let ra = (rec.ra_deg as f64).to_radians();
            let dec = (rec.dec_deg as f64).to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch: now,
                    station_code: None,
                    position: Position::StateVector {
                        p,
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    },
                    name: fc.name.clone(),
                    value: rec.value as f64,
                },
                fc.clone(),
            ));
        }
        if off != buf.len() {
            return ExtractResult::Measurements(vec![]);
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "decaps_dr2_stars" {
        let Some(epoch) = src.catalog_epoch else {
            return ExtractResult::Measurements(vec![]);
        };
        if !epoch.is_finite() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(stars) = crate::decaps::parse_table(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<&FieldConfig> = src
            .extracts
            .iter()
            .filter_map(|e| match e {
                Extract::Field(fc) => Some(fc),
                _ => None,
            })
            .collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for star in &stars {
            let ra = star.ra_deg.to_radians();
            let dec = star.dec_deg.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            for comp in 1..=crate::decaps::COMP_MAX {
                let Some(name) = crate::decaps::component_name(comp) else {
                    continue;
                };
                let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                    continue;
                };
                let Some(value) = crate::decaps::component_value(star, comp) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    (*fc).clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "catalog_allwise_psd" {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let Ok(text) = std::fs::read_to_string(body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(sources) = allwise::parse_votable(&text) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for s in &sources {
            let ra = s.ra.to_radians();
            let dec = s.dec.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            for comp in 1..=allwise::COMP_MAX {
                let Some(name) = allwise::component_name(comp) else {
                    continue;
                };
                let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                    continue;
                };
                let Some(value) = allwise::component_value(s, comp) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    (*fc).clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if matches!(src.format.as_str(), "blinkverse" | "blinkverse_frb") {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(table) = blinkverse::parse_bin(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        return ExtractResult::Measurements(blinkverse_frb_channels(&table, &fields, epoch));
    }
    if src.format == "alerce_ztf" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(table) = alerce_ztf::parse_json(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        return ExtractResult::Measurements(alerce_ztf_channels(&table, &fields, lsk));
    }
    if src.format == "lamost_dr10" {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(table) = lamost::parse_tsv(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        return ExtractResult::Measurements(lamost_channels(&table, &fields, epoch));
    }
    if src.format == "osc_transients" {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(table) = osc::parse_json(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        return ExtractResult::Measurements(osc_channels(&table, &fields, epoch));
    }
    if src.format == "heasarc_w3browse" {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(table) = heasarc_w3browse::parse_bin(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        return ExtractResult::Measurements(heasarc_w3browse_channels(&table, &fields, epoch));
    }
    if src.format == "entsoe_unavailability" {
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for (start, end, business_code, quantity, area) in entsoe_records(body) {
            let Some(value) = quantity else {
                continue;
            };
            let tau = end - start;
            if !tau.is_finite() || tau <= 0.0 {
                continue;
            }
            let Some(epoch) = lsk.unix_to_tdb(start) else {
                continue;
            };
            let mut record_fc = fc.clone();
            record_fc.tau = tau;
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: Some(format!("{area}:{business_code}")),
                    position: Position::Source,
                    name: fc.name.clone(),
                    value,
                },
                record_fc,
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "twomass_psc" {
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(rows) = twomass::parse_tsv(text) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for r in &rows {
            if !r.ra_deg.is_finite() || !r.dec_deg.is_finite() {
                continue;
            }
            let ra = r.ra_deg.to_radians();
            let dec = r.dec_deg.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            for comp in 1..=twomass::COMP_MAX {
                let Some(name) = twomass::component_name(comp) else {
                    continue;
                };
                let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                    continue;
                };
                let Some(value) = twomass::component_value(r, comp) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    (*fc).clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "swarm_tec" {
        let Ok(buf) = std::fs::read(body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(records) = crate::archivar::swarm_tec::parse_raw(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for rec in &records {
            let Some(epoch) = lsk.unix_to_tdb(rec.t_unix) else {
                continue;
            };
            let (sa, ca) = rec.lon.to_radians().sin_cos();
            let (sd, cd) = rec.lat.to_radians().sin_cos();
            let radius_m = rec.radius_km * 1000.0;
            let p = [cd * ca * radius_m, cd * sa * radius_m, sd * radius_m];
            for fc in &fields {
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value: rec.vtec,
                    },
                    fc.clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "wallaby_pdr2" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        let Some(sources) = wallaby::parse_tsv(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for s in &sources {
            let ra = s.ra.to_radians();
            let dec = s.dec.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let Some(d) = s
                .dist_h
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|mpc| mpc * 1.0e6 * PARSEC_M)
            else {
                continue;
            };
            let p = [cd * ca * d, cd * sa * d, sd * d];
            for fc in &fields {
                let Some(value) = s.value_by_key(&fc.key) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: s.freq,
                        bin_width: 0.0,
                        epoch: now,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    fc.clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "hips3d" {
        let mut buf = Vec::new();
        if let Ok(mut f) = std::fs::File::open(body) {
            use std::io::Read;
            f.read_to_end(&mut buf).ok();
        }
        if hips3d::parse_bin(&buf).is_none() {
            return ExtractResult::Measurements(vec![]);
        }
        return ExtractResult::Measurements(vec![]);
    }
    if src.format == "catalog_charm2" {
        let Ok(text) = std::fs::read_to_string(body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(stars) = charm2::parse_crossmatch_tsv(&text) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for s in &stars {
            let plx = match s.plx_mas {
                Some(p) if p.is_finite() && p > 0.0 => p,
                _ => continue,
            };
            let d = PARSEC_M * 1000.0 / plx;
            let ra = s.ra.to_radians();
            let dec = s.dec.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca * d, cd * sa * d, sd * d];
            for comp in 1..=charm2::COMP_MAX {
                let Some(name) = charm2::component_name(comp) else {
                    continue;
                };
                let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                    continue;
                };
                let Some(value) = charm2::component_value(s, comp) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch: now,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    (*fc).clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "exofop_toi" {
        let Ok(bytes) = std::fs::read(body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(rows) = exofop::parse_toi_csv(&bytes) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::with_capacity(rows.len());
        for rec in &rows {
            let ra = rec.ra_deg.to_radians();
            let dec = rec.dec_deg.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch: now,
                    station_code: None,
                    position: Position::StateVector {
                        p,
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    },
                    name: fc.name.clone(),
                    value: rec.depth_ppm,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "arpansa" || src.format == "uvxml" {
        let Some(tau) = field_tau(src, "uv_index", body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fc = FieldConfig {
            key: "uv_index".to_string(),
            name: "uv_index".to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: "UVI".to_string(),
            freq: 0.0,
            bin_width: 0.0,
            fold: None,
            aperture: Aperture::None,
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        let frame_name = frame_body_name(&src.frame());
        for r in crate::archivar::arpansa::parse_uv_xml(body) {
            let Some((lat, lon)) = crate::archivar::arpansa::station_coords(&r.id) else {
                continue;
            };
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch: now,
                    station_code: None,
                    position: Position::Surface {
                        body_name: frame_name.clone(),
                        lat,
                        lon,
                        alt: 0.0,
                    },
                    name: r.id,
                    value: r.index,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "igra_zip" {
        let Some(text) = std::fs::read(body)
            .ok()
            .and_then(|b| unzip(&b))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        else {
            return ExtractResult::Measurements(vec![]);
        };
        let fcfg = |name: &str, unit: &str| -> Option<FieldConfig> {
            let tau = field_tau(src, name, &text)?;
            Some(FieldConfig {
                key: name.to_string(),
                name: name.to_string(),
                band_id: None,
                tau,
                tau_src: crate::archivar::types::TauSource::Measured,
                unit: unit.to_string(),
                freq: 0.0,
                bin_width: 0.0,
                fold: None,
                aperture: Aperture::None,
            })
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for s in crate::archivar::igra::parse_igra(&text) {
            for lvl in &s.levels {
                let Some(alt) = lvl.gph_m else {
                    continue;
                };
                let position = Position::Surface {
                    body_name: frame_body_name(&src.frame()),
                    lat: s.lat,
                    lon: s.lon,
                    alt,
                };
                let emitted: [(Option<f64>, Option<FieldConfig>); 6] = [
                    (
                        lvl.press_pa.map(|p| p / 100.0),
                        fcfg("igra_air_pressure_hpa", "hPa"),
                    ),
                    (lvl.temp_c, fcfg("igra_air_temp_c", "C")),
                    (lvl.wspd_ms, fcfg("igra_wind_speed_ms", "m/s")),
                    (lvl.wdir_deg, fcfg("igra_wind_direction_deg", "deg")),
                    (lvl.rh_pct, fcfg("igra_relative_humidity_pct", "%")),
                    (lvl.dpdp_c, fcfg("igra_dewpoint_c", "C")),
                ];
                for (value, fc) in emitted {
                    if let (Some(v), Some(fc)) = (value, fc) {
                        channels.push((
                            Channel {
                                z: 0.0,
                                freq: 0.0,
                                bin_width: 0.0,
                                epoch: now,
                                station_code: None,
                                position: position.clone(),
                                name: fc.name.clone(),
                                value: v,
                            },
                            fc,
                        ));
                    }
                }
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "fugin_cube" {
        let buf = match std::fs::read(body) {
            Ok(b) => b,
            Err(_) => return ExtractResult::Measurements(vec![]),
        };
        let Some(pixels) = crate::archivar::fugin::parse_fugin_cube(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(tau) = field_tau(src, "fugin_moment0", body) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fc = FieldConfig {
            key: "fugin_moment0".to_string(),
            name: "fugin_moment0".to_string(),
            band_id: None,
            tau,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: "K m/s".to_string(),
            freq: 0.0,
            bin_width: 0.0,
            fold: None,
            aperture: Aperture::None,
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::with_capacity(pixels.len());
        for p in &pixels {
            let ra = p.ra_deg.to_radians();
            let dec = p.dec_deg.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch: now,
                    station_code: None,
                    position: Position::StateVector {
                        p: [cd * ca, cd * sa, sd],
                        v: [0.0, 0.0, 0.0],
                        track: false,
                    },
                    name: fc.name.clone(),
                    value: p.moment0_k_ms,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "ebhis_hpx_series" {
        let buf = match std::fs::read(body) {
            Ok(b) => b,
            Err(_) => return ExtractResult::Measurements(vec![]),
        };
        let Some(records) = ebhis::parse_bin(&buf) else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let epoch = match src.catalog_epoch {
            Some(e) if e.is_finite() => e,
            _ => now,
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for rec in &records {
            let theta = (90.0 - rec.glat).to_radians();
            let phi = rec.glon.to_radians();
            let (ra_deg, dec_deg) = crate::mathematikerin::healpix::galactic_to_icrs(theta, phi);
            let ra = ra_deg.to_radians();
            let dec = dec_deg.to_radians();
            let (sa, ca) = ra.sin_cos();
            let (sd, cd) = dec.sin_cos();
            let p = [cd * ca, cd * sa, sd];
            for comp in 0..ebhis::N_CHANNELS as u32 {
                let name = ebhis::component_name(comp);
                let Some(fc) = fields.iter().find(|fc| fc.name == name) else {
                    continue;
                };
                let Some(value) = ebhis::component_value(rec, comp) else {
                    continue;
                };
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: spectral::SPECTRAL_NO_BAND,
                        bin_width: spectral::SPECTRAL_NO_BAND,
                        epoch,
                        station_code: None,
                        position: Position::StateVector {
                            p,
                            v: [0.0, 0.0, 0.0],
                            track: false,
                        },
                        name: fc.name.clone(),
                        value,
                    },
                    fc.clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "ndk" {
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let m0_fc = fc.clone();
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for ev in crate::archivar::ndk::parse_ndk(body) {
            let m0_nm = ev.scalar_moment_dyne_cm() * 1e-7;
            if !m0_nm.is_finite() || m0_nm <= 0.0 {
                continue;
            }
            let position = Position::Surface {
                body_name: frame_body_name(&src.frame()),
                lat: ev.centroid_lat,
                lon: ev.centroid_lon,
                alt: 0.0,
            };
            let Some(epoch) = ymd_to_days(ev.year as i64, ev.month, ev.day)
                .map(|d| d as f64 * 86400.0)
                .and_then(|unix| lsk.unix_to_tdb(unix))
            else {
                continue;
            };
            channels.push((
                Channel {
                    z: ev.centroid_depth_km,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: None,
                    position: position.clone(),
                    name: m0_fc.name.clone(),
                    value: m0_nm,
                },
                m0_fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "gistemp_aod550_axis_value_text"
        || src.format == "godas_pottmp_axis_value_text"
        || src.format == "openmeteo_pollen_axis_value_text"
        || src.format == "openmeteo_flood_axis_value_text"
        || src.format == "nasa_power_t2m_axis_value_text"
        || src.format == "dhm_stage"
    {
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Frame::Surface { lat, lon, alt, .. } = &src.frame() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(alt) = *alt else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for (unix, value) in crate::archivar::geo::parse_axis_value_text(body) {
            let Some(epoch) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: None,
                    position: Position::Surface {
                        body_name: frame_body_name(&src.frame()),
                        lat: *lat,
                        lon: *lon,
                        alt,
                    },
                    name: fc.name.clone(),
                    value,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "kc2g_stations" {
        let Frame::Surface { alt, .. } = &src.frame() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(alt) = *alt else {
            return ExtractResult::Measurements(vec![]);
        };
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for row in crate::archivar::geo::parse_kc2g_stations(body) {
            let Some(epoch) = lsk.unix_to_tdb(row.unix) else {
                continue;
            };
            let position = Position::Surface {
                body_name: frame_body_name(&src.frame()),
                lat: row.lat,
                lon: row.lon,
                alt,
            };
            for fc in &fields {
                let Some((_, value)) = row.values.iter().find(|(k, _)| k == &fc.key) else {
                    continue;
                };
                if !value.is_finite() {
                    continue;
                }
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch,
                        station_code: None,
                        position: position.clone(),
                        name: fc.name.clone(),
                        value: *value,
                    },
                    fc.clone(),
                ));
            }
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "osha_cehd_si_axis_value_text" {
        let fields: Vec<FieldConfig> = src.extracts.iter().flat_map(extract_fields).collect();
        if fields.is_empty() {
            return ExtractResult::Measurements(vec![]);
        }
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for (unix, lat, lon, value, unit) in
            crate::archivar::geo::parse_axis_position_value_text(body)
        {
            let Some(epoch) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            let unit_norm = normalize_unit(unit);
            let Some(fc) = fields
                .iter()
                .find(|fc| normalize_unit(&fc.unit) == unit_norm)
            else {
                continue;
            };
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: None,
                    position: Position::Surface {
                        body_name: frame_body_name(&src.frame()),
                        lat,
                        lon,
                        alt: 0.0,
                    },
                    name: fc.name.clone(),
                    value,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "trishuli_stage" {
        let Some(station_id) = src
            .station_code
            .as_deref()
            .and_then(|s| s.trim().parse::<u32>().ok())
        else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(station) = crate::archivar::geo::parse_dhm_stage(body, station_id) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Frame::Surface { lat, lon, alt, .. } = &src.frame() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(alt) = *alt else {
            return ExtractResult::Measurements(vec![]);
        };
        let (station_lat, station_lon, station_alt) = match (station.lat, station.lon) {
            (Some(station_lat), Some(station_lon)) => (station_lat, station_lon, alt),
            _ => (*lat, *lon, alt),
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for (unix, value) in station.series {
            let Some(epoch) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: None,
                    position: Position::Surface {
                        body_name: frame_body_name(&src.frame()),
                        lat: station_lat,
                        lon: station_lon,
                        alt: station_alt,
                    },
                    name: fc.name.clone(),
                    value,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    if src.format == "cdf" {
        if let Some(result) = crate::cdf::extract_witness_channels(src, body, lsk) {
            return result;
        }
        return crate::cdf25::extract_witness_channels(src, body, lsk);
    }
    if src.format == "openmadrigal" {
        let Some(print) = crate::archivar::openmadrigal::parse_isprint(body.as_bytes()) else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(Extract::Field(fc)) = src.extracts.first() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Frame::Surface { lat, lon, alt, .. } = &src.frame() else {
            return ExtractResult::Measurements(vec![]);
        };
        let Some(alt) = *alt else {
            return ExtractResult::Measurements(vec![]);
        };
        let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
        for (unix, value) in print.series("UT1_UNIX", &fc.key) {
            let Some(epoch) = lsk.unix_to_tdb(unix) else {
                continue;
            };
            channels.push((
                Channel {
                    z: 0.0,
                    freq: 0.0,
                    bin_width: 0.0,
                    epoch,
                    station_code: None,
                    position: Position::Surface {
                        body_name: frame_body_name(&src.frame()),
                        lat: *lat,
                        lon: *lon,
                        alt,
                    },
                    name: fc.name.clone(),
                    value,
                },
                fc.clone(),
            ));
        }
        return ExtractResult::Measurements(channels);
    }
    let mut channels: Vec<(Channel, FieldConfig)> = Vec::new();
    let mut extracted: HashMap<String, f64> = HashMap::new();
    let packed_text: Option<String> = match src.format.as_str() {
        "csv_zip" => std::fs::read(body)
            .ok()
            .and_then(|b| unzip(&b))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        "csv_gz" => std::fs::read(body)
            .ok()
            .and_then(|b| gunzip(&b))
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        _ => None,
    };
    let parsed_json = if src.format == "csv_zip" || src.format == "csv_gz" {
        let rows_only = src
            .extracts
            .iter()
            .all(|e| matches!(e, Extract::Rows { .. }));
        if rows_only {
            None
        } else {
            packed_text.as_deref().and_then(csv_to_json)
        }
    } else if src.format == "csv" {
        let text = match std::fs::read_to_string(body) {
            Ok(t) => t,
            Err(_) => body.to_string(),
        };
        let csv = text.as_str();
        if src.extracts.iter().any(|e| matches!(e, Extract::Hapi(_))) {
            hapi_csv_body(src, csv).or_else(|| csv_to_json(csv))
        } else {
            csv_to_json(csv)
        }
    } else if src.format == "free text" {
        let text = body_text(body);
        text_to_json(&text)
    } else if src.format == "tap" {
        tap_body_to_json(&src.url, body)
    } else if src.format == "votable" {
        let text = body_text(body);
        votable_to_json(&text)
    } else if src.format == "asu-tsv" {
        let text = body_text(body);
        tsv_to_json(&text)
    } else if src.format == "html" {
        let text = body_text(body);
        html_to_json(&text)
    } else if src.format == "json" || src.format.is_empty() || src.format == "universal" {
        let text = match std::fs::read_to_string(body) {
            Ok(t) => t,
            Err(_) => body.to_string(),
        };
        let body = text
            .strip_prefix("OK")
            .and_then(|r| r.strip_prefix('\n').or_else(|| r.strip_prefix("\r\n")))
            .unwrap_or(text.as_str());
        let parsed = parse_json(body);
        match parsed {
            Some(j)
                if src.format != "universal"
                    && !src.extracts.iter().any(|e| matches!(e, Extract::Hapi(_))) =>
            {
                tap_to_json(&j).or(Some(j))
            }
            other => other,
        }
    } else if src.format == "fits" {
        std::fs::read(body).ok().as_deref().and_then(fits_to_json)
    } else if src.format == "tar_gz_yaml" {
        let wanted: Vec<String> = src
            .extracts
            .iter()
            .flat_map(extract_fields)
            .filter_map(|fc| fc.key.split('.').next().map(str::to_string))
            .collect();
        tar_gz_yaml_to_json(body, &wanted)
    } else if src.format == "tar_fits" {
        let wanted: Vec<String> = src
            .extracts
            .iter()
            .flat_map(extract_fields)
            .filter_map(|fc| fc.key.split('.').next().map(str::to_string))
            .collect();
        tar_fits_to_json(body, &wanted)
    } else if src.format == "camera_angles" {
        let text = body_text(body);
        camera_angles_to_json(&text)
    } else {
        None
    };
    let parsed_json = match parsed_json {
        Some(j) => Some(j),
        None if src.extracts.iter().any(|e| matches!(e, Extract::Hapi(_)))
            && matches!(src.format.as_str(), "" | "json" | "universal") =>
        {
            hapi_csv_body(src, body)
        }
        other => other,
    };
    let auto_extracts: Option<Vec<Extract>>;
    let effective_extracts: &[Extract] = if src.format == "universal" && src.extracts.is_empty() {
        if let Some(ref j) = parsed_json {
            auto_extracts = Some(universal_auto_detect(j));
            if let Some(ref auto) = auto_extracts {
                auto.as_slice()
            } else {
                return ExtractResult::Measurements(vec![]);
            }
        } else {
            return ExtractResult::Measurements(vec![]);
        }
    } else {
        &src.extracts
    };
    for ext in effective_extracts {
        match ext {
            Extract::Field(fc) => {
                if let Some(ref j) = parsed_json
                    && let Some(v) = jnum(j, &fc.key)
                {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::First(fc, filter) => {
                if let Some(ref j) = parsed_json
                    && let Some(v) = jfirst_where(j, &fc.key, filter.as_ref())
                {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::Last(fc, filter) => {
                if let Some(ref j) = parsed_json {
                    if let Some(v) = jlast_where(j, &fc.key, filter.as_ref()) {
                        extracted.insert(fc.name.clone(), v);
                    }
                } else if fc.key == "line"
                    && let Some(v) = body
                        .lines()
                        .rev()
                        .filter(|l| {
                            let t = l.trim();
                            !t.is_empty() && !t.starts_with('#')
                        })
                        .find_map(|l| {
                            split_data_line(l)
                                .last()
                                .and_then(|c| c.trim_matches('"').parse::<f64>().ok())
                        })
                {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::Count(fc) => {
                let v = if src.format == "csv" || fc.key == "lines" {
                    Some(
                        body.lines()
                            .filter(|l| !l.trim().is_empty() && !l.trim().starts_with('#'))
                            .count() as f64,
                    )
                } else {
                    parsed_json.as_ref().and_then(|j| jcount(j, &fc.key))
                };
                if let Some(v) = v {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::LastRow(fc) => {
                if src.format == "csv" {
                    if let Some(v) = text_last_col(body, &fc.key) {
                        extracted.insert(fc.name.clone(), v);
                    }
                } else if let Some(ref j) = parsed_json {
                    if let Some(v) = j2d_last_row(j, &fc.key) {
                        extracted.insert(fc.name.clone(), v);
                    }
                } else if let Some(v) = text_last_col(body, &fc.key) {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::Path(fc) => {
                if let Some(ref j) = parsed_json
                    && let Some(v) = jpath(j, &fc.key)
                {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::Deep(fc) => {
                if let Some(ref j) = parsed_json
                    && let Some(v) = jdeep_find_num(j, &fc.key)
                {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::LastLine(n) => {
                if let Some(v) = body
                    .lines()
                    .rfind(|l| {
                        let t = l.trim();
                        !t.is_empty() && !t.starts_with('#')
                    })
                    .and_then(|line| {
                        split_data_line(line)
                            .into_iter()
                            .filter_map(|t| t.parse::<f64>().ok())
                            .next_back()
                    })
                {
                    extracted.insert(n.clone(), v);
                }
            }
            Extract::ObjLast(fc) => {
                if let Some(ref j) = parsed_json
                    && let Some(obj) = jpath_val(j, &fc.key)
                    && let JsonVal::Obj(m) = obj
                    && let Some(last_key) = m.keys().max_by(|a, b| {
                        if let (Ok(ka), Ok(kb)) = (a.parse::<i64>(), b.parse::<i64>()) {
                            ka.cmp(&kb)
                        } else {
                            a.cmp(b)
                        }
                    })
                    && let Some(val) = m.get(last_key).and_then(scalar_of)
                {
                    extracted.insert(fc.name.clone(), val);
                }
            }
            Extract::Regex(fc) => {
                if let Some(v) = extract_regex_val(body, &fc.key) {
                    extracted.insert(fc.name.clone(), v);
                }
            }
            Extract::XmlCount(tag, n) => {
                let count = body.matches(&format!("<{}>", tag)).count() as f64;
                extracted.insert(n.clone(), count);
            }
            Extract::LastObj(fk, fv, ek, n) => {
                if let Some(ref j) = parsed_json
                    && let JsonVal::Arr(arr) = j
                {
                    for v in arr.iter().rev() {
                        if let JsonVal::Obj(o) = v
                            && let Some(JsonVal::Str(s)) = o.get(fk)
                            && s == fv
                            && let Some(val) = jnum(v, ek)
                        {
                            extracted.insert(n.clone(), val);
                            break;
                        }
                    }
                }
            }
            Extract::Map {
                arr_path,
                lat_key,
                lon_key,
                alt_key,
                epoch_key,
                val_key,
                alt_scale,
                vel_key,
                vel_scale,
                trk_key,
                vr_key,
                fields,
                lat_sign,
                lon_sign,
                epoch_scale,
                tau_key,
                mag_type_key,
            } => {
                let eff_lat_key = lat_key.clone();
                let eff_lon_key = lon_key.clone();
                let eff_epoch_key = epoch_key.clone();
                if let Some(ref j) = parsed_json {
                    let rows: Vec<&JsonVal> = match jpath_val(j, arr_path) {
                        Some(JsonVal::Arr(arr)) => arr.iter().collect(),
                        Some(obj @ JsonVal::Obj(_)) => vec![obj],
                        _ => Vec::new(),
                    };
                    {
                        for v in rows {
                            let lat = key_or_constant(&eff_lat_key, v);
                            let lon = key_or_constant(&eff_lon_key, v);
                            let alt = if alt_key.is_empty() {
                                Some(0.0)
                            } else {
                                match jpath(v, alt_key) {
                                    Some(a) => Some(a * alt_scale),
                                    None => Some(0.0),
                                }
                            };
                            let position = match (lat, lon, alt) {
                                (Some(la), Some(lo), Some(al)) => {
                                    let mut lat_val = la;
                                    if let Some(sign_key) = lat_sign
                                        && let Some(vv) = jpath_val(v, sign_key)
                                        && let JsonVal::Str(s) = vv
                                        && (s.contains('S') || s.contains('s'))
                                    {
                                        lat_val = -la;
                                    }
                                    let mut lon_val = lo;
                                    if let Some(sign_key) = lon_sign
                                        && let Some(vv) = jpath_val(v, sign_key)
                                        && let JsonVal::Str(s) = vv
                                        && (s.contains('W') || s.contains('w'))
                                    {
                                        lon_val = -lo;
                                    }
                                    let speed = if vel_key.is_empty() {
                                        None
                                    } else {
                                        jpath(v, vel_key).map(|s| s * vel_scale)
                                    };
                                    let track = if trk_key.is_empty() {
                                        None
                                    } else {
                                        jpath(v, trk_key)
                                    };
                                    let vrate = if vr_key.is_empty() {
                                        None
                                    } else {
                                        jpath(v, vr_key).map(|s| s * vel_scale)
                                    };
                                    if let (Some(sp), Some(tr)) = (speed, track) {
                                        Position::SurfaceFlow {
                                            body_name: frame_body_name(&src.frame()),
                                            lat: lat_val,
                                            lon: lon_val,
                                            alt: al,
                                            speed: sp,
                                            track: tr,
                                            vrate,
                                        }
                                    } else {
                                        Position::Surface {
                                            body_name: frame_body_name(&src.frame()),
                                            lat: lat_val,
                                            lon: lon_val,
                                            alt: al,
                                        }
                                    }
                                }
                                (_, _, _) => match &src.frame() {
                                    crate::archivar::Frame::Barycenter { body_name, scale } => {
                                        Position::Barycenter {
                                            body_name: body_name.clone(),
                                            scale: *scale,
                                        }
                                    }
                                    _ => continue,
                                },
                            };
                            let epoch = if eff_epoch_key.is_empty() {
                                now
                            } else if let Some(ev) = jpath_val(v, &eff_epoch_key) {
                                match ev {
                                    JsonVal::Str(s) => {
                                        if let Some(t) = parse_iso_tdb(s, lsk) {
                                            t
                                        } else {
                                            continue;
                                        }
                                    }
                                    JsonVal::Num(n) => match lsk.unix_to_tdb(*n * epoch_scale) {
                                        Some(t) => t,
                                        None => continue,
                                    },
                                    _ => continue,
                                }
                            } else {
                                continue;
                            };
                            let row_tau: Option<f64> = if tau_key.is_empty() {
                                None
                            } else {
                                match jpath(v, tau_key) {
                                    Some(t) if t > 0.0 => Some(t),
                                    Some(_) => continue,
                                    None => None,
                                }
                            };
                            for fc in fields {
                                if !val_key.is_empty() && fc.name != *val_key {
                                    continue;
                                }
                                let mut raw = jpath(v, &fc.key);
                                if !mag_type_key.is_empty()
                                    && fc.unit.eq_ignore_ascii_case("mw")
                                    && let Some(t) = jstr(v, mag_type_key)
                                    && !is_moment_magnitude(&t)
                                {
                                    continue;
                                }
                                let mut transformed = false;
                                if let Some((op, key_b)) = &fc.fold {
                                    raw = fold_value(raw, jpath(v, key_b), *op);
                                } else if let Some(ref mag_key) = src.flux_from_mag
                                    && fc.key == *mag_key
                                {
                                    raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                    transformed = true;
                                }
                                let val = match raw {
                                    Some(vv) => vv,
                                    None => continue,
                                };
                                if !val.is_finite() {
                                    continue;
                                }
                                let mut eff_fc = (*fc).clone();
                                if transformed {
                                    eff_fc.unit.clear();
                                }
                                if let Some(t) = row_tau {
                                    eff_fc.tau = t;
                                }
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch,
                                        station_code: None,
                                        position: position.clone(),
                                        name: fc.name.clone(),
                                        value: val,
                                    },
                                    eff_fc,
                                ));
                            }
                        }
                    }
                }
            }
            Extract::ProfileMap {
                arr_path,
                lat_key,
                lon_key,
                epoch_key,
                pressure_var,
                pressure_scale,
                fields,
            } => {
                if let Some(ref j) = parsed_json {
                    let rows: Vec<&JsonVal> = match jpath_val(j, arr_path) {
                        Some(JsonVal::Arr(arr)) => arr.iter().collect(),
                        Some(obj @ JsonVal::Obj(_)) => vec![obj],
                        _ => Vec::new(),
                    };
                    for v in rows {
                        let lat = jpath(v, lat_key);
                        let lon = jpath(v, lon_key);
                        if let (Some(la), Some(lo)) = (lat, lon) {
                            let epoch = if epoch_key.is_empty() {
                                now
                            } else if let Some(ev) = jpath_val(v, epoch_key) {
                                match ev {
                                    JsonVal::Str(s) => {
                                        if let Some(t) = parse_iso_tdb(s, lsk) {
                                            t
                                        } else {
                                            continue;
                                        }
                                    }
                                    JsonVal::Num(n) => match lsk.unix_to_tdb(*n) {
                                        Some(t) => t,
                                        None => continue,
                                    },
                                    _ => continue,
                                }
                            } else {
                                continue;
                            };
                            let data = match jpath_val(v, "data") {
                                Some(JsonVal::Arr(d)) => d,
                                _ => continue,
                            };
                            let (var_names, pressure_idx) = match jpath_val(v, "data_info") {
                                Some(JsonVal::Arr(info)) => {
                                    let names: Vec<String> = match info.first() {
                                        Some(JsonVal::Arr(n)) => n
                                            .iter()
                                            .filter_map(|e| match e {
                                                JsonVal::Str(s) => Some(s.clone()),
                                                _ => None,
                                            })
                                            .collect(),
                                        _ => Vec::new(),
                                    };
                                    let pidx = names.iter().position(|n| n == pressure_var);
                                    (names, pidx)
                                }
                                _ => (Vec::new(), None),
                            };
                            let pidx = match pressure_idx {
                                Some(i) => i,
                                None => continue,
                            };
                            let pressure = match data.get(pidx) {
                                Some(JsonVal::Arr(p)) => p,
                                _ => continue,
                            };
                            let n_levels = pressure.len();
                            for fc in fields {
                                let vidx = match var_names.iter().position(|n| *n == fc.key) {
                                    Some(i) => i,
                                    None => continue,
                                };
                                let values = match data.get(vidx) {
                                    Some(JsonVal::Arr(a)) => a,
                                    _ => continue,
                                };
                                for k in 0..n_levels {
                                    let p = match pressure.get(k) {
                                        Some(JsonVal::Num(x)) => *x,
                                        _ => continue,
                                    };
                                    let val = match values.get(k) {
                                        Some(JsonVal::Num(x)) => *x,
                                        _ => continue,
                                    };
                                    if !val.is_finite() {
                                        continue;
                                    }
                                    let position = Position::Surface {
                                        body_name: frame_body_name(&src.frame()),
                                        lat: la,
                                        lon: lo,
                                        alt: -p * pressure_scale,
                                    };
                                    channels.push((
                                        Channel {
                                            z: 0.0,
                                            freq: fc.freq,
                                            bin_width: fc.bin_width,
                                            epoch,
                                            position,
                                            station_code: src.station_code.clone(),
                                            name: fc.name.clone(),
                                            value: val,
                                        },
                                        fc.clone(),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            Extract::EpnCore {
                arr_path,
                body_key,
                lon_min_key,
                lon_max_key,
                lat_min_key,
                lat_max_key,
                alt_min_key,
                alt_max_key,
                s_region_key,
                epoch_key,
                epoch_mjd,
                val_key,
                fields,
            } => {
                if let Some(ref j) = parsed_json {
                    let rows: Vec<&JsonVal> = match jpath_val(j, arr_path) {
                        Some(JsonVal::Arr(arr)) => arr.iter().collect(),
                        Some(obj @ JsonVal::Obj(_)) => vec![obj],
                        _ => Vec::new(),
                    };
                    for v in rows {
                        let body_name = if body_key.is_empty() {
                            frame_body_name(&src.frame())
                        } else {
                            match jstr(v, body_key) {
                                Some(s) if !s.trim().is_empty() => s.trim().to_ascii_lowercase(),
                                _ => frame_body_name(&src.frame()),
                            }
                        };
                        let lon = region_midpoint(v, lon_min_key, lon_max_key, s_region_key, 0);
                        let lat = region_midpoint(v, lat_min_key, lat_max_key, s_region_key, 1);
                        let (Some(lon), Some(lat)) = (lon, lat) else {
                            continue;
                        };
                        if !(lat.is_finite() && (-90.0..=90.0).contains(&lat) && lon.is_finite()) {
                            continue;
                        }
                        let alt = if alt_min_key.is_empty() && alt_max_key.is_empty() {
                            0.0
                        } else {
                            match region_midpoint(v, alt_min_key, alt_max_key, "", 2) {
                                Some(a) if a.is_finite() => a,
                                _ => continue,
                            }
                        };
                        let epoch = if epoch_key.is_empty() {
                            now
                        } else if let Some(ev) = jpath_val(v, epoch_key) {
                            match ev {
                                JsonVal::Str(s) => match parse_iso_tdb(s, lsk) {
                                    Some(t) => t,
                                    None => continue,
                                },
                                JsonVal::Num(n) if *epoch_mjd => {
                                    match crate::maxi::mjd_to_tdb(*n, lsk) {
                                        Some(t) => t,
                                        None => continue,
                                    }
                                }
                                JsonVal::Num(n) => match lsk.unix_to_tdb(*n) {
                                    Some(t) => t,
                                    None => continue,
                                },
                                _ => continue,
                            }
                        } else {
                            continue;
                        };
                        for fc in fields {
                            if !val_key.is_empty() && fc.name != *val_key {
                                continue;
                            }
                            let val = match jpath(v, &fc.key) {
                                Some(vv) => vv,
                                None => continue,
                            };
                            if !val.is_finite() {
                                continue;
                            }
                            channels.push((
                                Channel {
                                    z: 0.0,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch,
                                    station_code: None,
                                    position: Position::Surface {
                                        body_name: body_name.clone(),
                                        lat,
                                        lon,
                                        alt,
                                    },
                                    name: fc.name.clone(),
                                    value: val,
                                },
                                fc.clone(),
                            ));
                        }
                    }
                }
            }
            Extract::Flatten {
                arr_path,
                geom_path,
                epoch_key,
                fields,
            } => {
                if let Some(ref j) = parsed_json
                    && let Some(JsonVal::Arr(arr)) = jpath_val(j, arr_path)
                {
                    for v in arr.iter() {
                        let coords = if geom_path.is_empty() {
                            match jpath_val(v, "coordinates") {
                                Some(JsonVal::Arr(c)) => c,
                                _ => match v {
                                    JsonVal::Arr(c) => c,
                                    _ => continue,
                                },
                            }
                        } else {
                            let geom = match jpath_val(v, geom_path) {
                                Some(g) => g,
                                None => continue,
                            };
                            match jpath_val(geom, "coordinates") {
                                Some(JsonVal::Arr(c)) => c,
                                _ => match geom {
                                    JsonVal::Arr(c) => c,
                                    _ => continue,
                                },
                            }
                        };
                        let vertices = flatten_geojson_coords(coords);
                        if vertices.is_empty() {
                            continue;
                        }
                        let row_epoch = if !epoch_key.is_empty() {
                            match jpath(v, epoch_key) {
                                Some(ev) => ev,
                                None => continue,
                            }
                        } else {
                            continue;
                        };
                        for (lon, lat, z) in vertices {
                            let position = Position::Surface {
                                body_name: frame_body_name(&src.frame()),
                                lat,
                                lon,
                                alt: match z {
                                    Some(a) => a,
                                    None => continue,
                                },
                            };
                            for fc in fields {
                                let mut raw = jpath(v, &fc.key);
                                let mut transformed = false;
                                if let Some((op, key_b)) = &fc.fold {
                                    raw = fold_value(raw, jpath(v, key_b), *op);
                                } else if let Some(ref mag_key) = src.flux_from_mag
                                    && fc.key == *mag_key
                                {
                                    raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                    transformed = true;
                                }
                                let val = match raw {
                                    Some(vv) => vv,
                                    None => continue,
                                };
                                if !val.is_finite() {
                                    continue;
                                }
                                let mut eff_fc = (*fc).clone();
                                if transformed {
                                    eff_fc.unit.clear();
                                }
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch: row_epoch,
                                        station_code: None,
                                        position: position.clone(),
                                        name: fc.name.clone(),
                                        value: val,
                                    },
                                    eff_fc,
                                ));
                            }
                        }
                    }
                }
            }
            Extract::CmrPolygon {
                arr_path,
                fields,
                epoch_key,
                alt_key,
                val_key,
            } => {
                if let Some(ref j) = parsed_json
                    && let Some(JsonVal::Arr(arr)) = jpath_val(j, arr_path)
                {
                    for v in arr.iter() {
                        let polys = match jpath_val(v, "polygons") {
                            Some(JsonVal::Arr(p)) => p,
                            _ => continue,
                        };
                        let mut vertices: Vec<(f64, f64)> = Vec::new();
                        for ring_list in polys {
                            if let JsonVal::Arr(rings) = ring_list {
                                for ring_str_val in rings {
                                    if let JsonVal::Str(s) = ring_str_val {
                                        let nums: Vec<f64> = s
                                            .split_whitespace()
                                            .filter_map(|n| n.parse().ok())
                                            .collect();
                                        for pair in nums.chunks(2) {
                                            if pair.len() == 2 {
                                                vertices.push((pair[1], pair[0]));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if vertices.is_empty() {
                            continue;
                        }
                        let epoch = if epoch_key.is_empty() {
                            continue;
                        } else if let Some(ev) = jpath_val(v, epoch_key) {
                            match ev {
                                JsonVal::Str(s) => {
                                    if let Some(t) = parse_iso_tdb(s, lsk) {
                                        t
                                    } else {
                                        continue;
                                    }
                                }
                                JsonVal::Num(n) => match lsk.unix_to_tdb(*n) {
                                    Some(t) => t,
                                    None => continue,
                                },
                                _ => continue,
                            }
                        } else {
                            continue;
                        };
                        let alt = match alt_key {
                            k if k.is_empty() => continue,
                            _ => match jpath(v, alt_key) {
                                Some(a) => a,
                                None => continue,
                            },
                        };
                        for fc in fields {
                            if !val_key.is_empty() && fc.name != *val_key {
                                continue;
                            }
                            let mut raw = jpath(v, &fc.key);
                            let mut transformed = false;
                            if let Some(ref mag_key) = src.flux_from_mag
                                && fc.key == *mag_key
                            {
                                raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                transformed = true;
                            }
                            let val = match raw {
                                Some(vv) => vv,
                                None => continue,
                            };
                            if !val.is_finite() {
                                continue;
                            }
                            let mut eff_fc = (*fc).clone();
                            if transformed {
                                eff_fc.unit.clear();
                            }
                            for (lon, lat) in vertices.iter() {
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch,
                                        station_code: None,
                                        position: Position::Surface {
                                            body_name: frame_body_name(&src.frame()),
                                            lat: *lat,
                                            lon: *lon,
                                            alt,
                                        },
                                        name: fc.name.clone(),
                                        value: val,
                                    },
                                    eff_fc.clone(),
                                ));
                            }
                        }
                    }
                }
            }
            Extract::CelestialPolygon {
                arr_path,
                radius,
                fields,
                epoch_key,
                val_key,
            } => {
                if let Some(ref j) = parsed_json
                    && let Some(JsonVal::Arr(arr)) = jpath_val(j, arr_path)
                {
                    for v in arr.iter() {
                        let geom = match jpath_val(v, "geometry") {
                            Some(g) => g,
                            None => continue,
                        };
                        let coords = match jpath_val(geom, "coordinates") {
                            Some(JsonVal::Arr(c)) => c,
                            _ => continue,
                        };
                        let vertices = flatten_geojson_coords(coords);
                        if vertices.is_empty() || *radius <= 0.0 {
                            continue;
                        }
                        let row_epoch = if !epoch_key.is_empty() {
                            match jpath(v, epoch_key) {
                                Some(ev) => ev,
                                None => continue,
                            }
                        } else {
                            continue;
                        };
                        for fc in fields {
                            if !val_key.is_empty() && fc.name != *val_key {
                                continue;
                            }
                            let mut raw = jpath(v, &fc.key);
                            let mut transformed = false;
                            if let Some(ref mag_key) = src.flux_from_mag
                                && fc.key == *mag_key
                            {
                                raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                transformed = true;
                            }
                            let val = match raw {
                                Some(vv) => vv,
                                None => continue,
                            };
                            if !val.is_finite() {
                                continue;
                            }
                            let mut eff_fc = (*fc).clone();
                            if transformed {
                                eff_fc.unit.clear();
                            }
                            for (ra_deg, dec_deg, _z) in &vertices {
                                let ra = ra_deg.to_radians();
                                let dec = dec_deg.to_radians();
                                let (sa, ca) = ra.sin_cos();
                                let (sd, cd) = dec.sin_cos();
                                let p = [cd * ca * radius, cd * sa * radius, sd * radius];
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch: row_epoch,
                                        station_code: None,
                                        position: Position::StateVector {
                                            p,
                                            v: [0.0, 0.0, 0.0],
                                            track: false,
                                        },
                                        name: fc.name.clone(),
                                        value: val,
                                    },
                                    eff_fc.clone(),
                                ));
                            }
                        }
                    }
                }
            }
            Extract::Rows {
                last_line,
                lat_key,
                lon_key,
                fields,
                tau_key,
                epoch_cols,
                gates,
                bin_s,
                name_prefix,
            } => {
                let text: &str = packed_text.as_deref().unwrap_or(body);
                let position = match &src.frame() {
                    Frame::Surface { lat, lon, alt, .. } => {
                        let Some(alt) = *alt else {
                            eprintln!(
                                "rows in {} — frame declares no measured alt, rows skipped",
                                src.url
                            );
                            continue;
                        };
                        Position::Surface {
                            body_name: frame_body_name(&src.frame()),
                            lat: *lat,
                            lon: *lon,
                            alt,
                        }
                    }
                    Frame::Barycenter { body_name, scale } => Position::Barycenter {
                        body_name: body_name.clone(),
                        scale: *scale,
                    },
                    Frame::Manifest => Position::Source,
                };
                let csv_mode =
                    src.format == "csv" || src.format == "csv_zip" || src.format == "csv_gz";
                let split_row = |line: &str| -> Vec<String> {
                    if csv_mode {
                        split_csv_line(line)
                    } else {
                        split_data_line(line)
                            .into_iter()
                            .map(|s| s.to_string())
                            .collect()
                    }
                };
                let resolve_col = |key: &str| -> Option<usize> {
                    if let Ok(idx) = key.parse::<usize>() {
                        return Some(idx);
                    }
                    let lines: Vec<&str> = text
                        .lines()
                        .filter(|l| {
                            let t = l.trim();
                            !t.is_empty()
                        })
                        .collect();
                    let exact = lines.iter().find_map(|line| {
                        let s = line
                            .strip_prefix('#')
                            .map(|x| x.trim_start())
                            .unwrap_or(line.trim());
                        split_row(s)
                            .iter()
                            .position(|c| c.eq_ignore_ascii_case(key))
                    });
                    if exact.is_some() {
                        return exact;
                    }
                    lines.iter().find_map(|line| {
                        let s = line
                            .strip_prefix('#')
                            .map(|x| x.trim_start())
                            .unwrap_or(line.trim());
                        split_row(s).iter().position(|c| c.starts_with(key))
                    })
                };
                let lat_col = if lat_key.is_empty() {
                    None
                } else {
                    resolve_col(lat_key)
                };
                let lon_col = if lon_key.is_empty() {
                    None
                } else {
                    resolve_col(lon_key)
                };
                if (!lat_key.is_empty() && lat_col.is_none())
                    || (!lon_key.is_empty() && lon_col.is_none())
                {
                    eprintln!("rows lat/lon col unresolved in {} — rows skipped", src.url);
                    return ExtractResult::Measurements(Vec::new());
                }
                if lat_col.is_some() != lon_col.is_some() {
                    eprintln!(
                        "rows lat/lon in {} — both keys are required, rows skipped",
                        src.url
                    );
                    return ExtractResult::Measurements(Vec::new());
                }
                if (lat_col.is_some() || lon_col.is_some()) && *bin_s > 0 {
                    eprintln!(
                        "rows lat/lon with bin in {} — per-row position and bins are exclusive, rows skipped",
                        src.url
                    );
                    return ExtractResult::Measurements(Vec::new());
                }
                let col_fcs: Vec<(usize, Option<usize>, &FieldConfig)> = fields
                    .iter()
                    .filter_map(|fc| {
                        let idx = resolve_col(&fc.key)?;
                        let idx_b = match &fc.fold {
                            Some((_, kb)) => Some(resolve_col(kb)?),
                            None => None,
                        };
                        Some((idx, idx_b, fc))
                    })
                    .collect();
                let tau_col = if tau_key.is_empty() {
                    None
                } else {
                    resolve_col(tau_key)
                };
                let epoch_iso: Option<usize> = if epoch_cols.len() == 1 {
                    let idx = resolve_col(&epoch_cols[0]);
                    if idx.is_none() {
                        eprintln!("rows epoch col unresolved in {} — rows skipped", src.url);
                        return ExtractResult::Measurements(Vec::new());
                    }
                    idx
                } else {
                    None
                };
                let epoch_idxs: Option<Vec<Option<usize>>> = if epoch_cols.len() < 2 {
                    None
                } else {
                    let resolved: Vec<Option<usize>> = epoch_cols
                        .iter()
                        .enumerate()
                        .map(|(k, c)| {
                            if k >= 3 && c == "0" {
                                None
                            } else {
                                resolve_col(c)
                            }
                        })
                        .collect();
                    if resolved[..resolved.len().min(3)]
                        .iter()
                        .any(|i| i.is_none())
                    {
                        eprintln!("rows epoch cols unresolved in {} — rows skipped", src.url);
                        return ExtractResult::Measurements(Vec::new());
                    }
                    Some(resolved)
                };
                let lines: Vec<&str> = if *last_line {
                    text.lines()
                        .rev()
                        .find(|l| {
                            let t = l.trim();
                            !t.is_empty() && !t.starts_with('#')
                        })
                        .into_iter()
                        .collect()
                } else {
                    text.lines()
                        .filter(|l| {
                            let t = l.trim();
                            !t.is_empty() && !t.starts_with('#')
                        })
                        .collect()
                };
                let position_for_row = |cols: &[String]| -> Option<Position> {
                    let (Some(li), Some(oi)) = (lat_col, lon_col) else {
                        return Some(position.clone());
                    };
                    let lat = cols
                        .get(li)
                        .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok())?;
                    let lon = cols
                        .get(oi)
                        .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok())?;
                    if !lat.is_finite() || !lon.is_finite() {
                        return None;
                    }
                    let Frame::Surface { alt, .. } = &src.frame() else {
                        return None;
                    };
                    let alt = (*alt)?;
                    Some(Position::Surface {
                        body_name: frame_body_name(&src.frame()),
                        lat,
                        lon,
                        alt,
                    })
                };
                let row_vals = |line: &str| -> (Option<f64>, Vec<(usize, f64)>, Option<Position>) {
                    let cols = split_row(line.trim());
                    let row_pos = position_for_row(&cols);
                    let epoch: Option<f64> = match &epoch_idxs {
                        Some(idxs) => {
                            let mut n = [0i64; 5];
                            let mut read = true;
                            for (k, i) in idxs.iter().enumerate() {
                                match i {
                                    Some(idx) => {
                                        match cols
                                            .get(*idx)
                                            .and_then(|s| s.trim().parse::<i64>().ok())
                                        {
                                            Some(v) => n[k] = v,
                                            None => {
                                                read = false;
                                                break;
                                            }
                                        }
                                    }
                                    None => n[k] = 0,
                                }
                            }
                            if !read {
                                None
                            } else {
                                match crate::lsk::days_from_civil(n[0], n[1], n[2]) {
                                    Some(days) => {
                                        let unix = days as f64 * 86400.0
                                            + n[3] as f64 * 3600.0
                                            + n[4] as f64 * 60.0;
                                        lsk.unix_to_tdb(unix)
                                    }
                                    None => None,
                                }
                            }
                        }
                        None => match epoch_iso {
                            Some(idx) => cols.get(idx).and_then(|s| {
                                let t = s.trim().trim_matches('"');
                                parse_iso_tdb(t, lsk).or_else(|| {
                                    t.parse::<f64>().ok().and_then(|u| lsk.unix_to_tdb(u))
                                })
                            }),
                            None => Some(now),
                        },
                    };
                    let mut vals = Vec::new();
                    for (fi, (idx, idx_b, fc)) in col_fcs.iter().enumerate() {
                        let raw = cols
                            .get(*idx)
                            .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok());
                        let val = match (&fc.fold, idx_b) {
                            (Some((op, _)), Some(bi)) => fold_value(
                                raw,
                                cols.get(*bi)
                                    .and_then(|s| s.trim().trim_matches('"').parse::<f64>().ok()),
                                *op,
                            ),
                            _ => raw,
                        };
                        let val = match val {
                            Some(v) => v,
                            None => continue,
                        };
                        if let Some((_, lo, hi)) = gates.iter().find(|(k, _, _)| *k == fc.key)
                            && !(val >= *lo && val < *hi)
                        {
                            continue;
                        }
                        if !val.is_finite() {
                            continue;
                        }
                        vals.push((fi, val));
                    }
                    (epoch, vals, row_pos)
                };
                let series_name = |fc: &FieldConfig| -> String {
                    if name_prefix.is_empty() {
                        fc.name.clone()
                    } else {
                        format!("{}_{}", name_prefix, fc.name)
                    }
                };
                if *bin_s > 0 {
                    let dt = *bin_s as f64;
                    let mut sums: Vec<std::collections::BTreeMap<i64, (f64, u32)>> = col_fcs
                        .iter()
                        .map(|_| std::collections::BTreeMap::new())
                        .collect();
                    for line in lines {
                        let (epoch, vals, _) = row_vals(line);
                        let Some(epoch) = epoch else { continue };
                        let bin_i = (epoch / dt).floor() as i64;
                        for (fi, v) in vals {
                            let e = sums[fi].entry(bin_i).or_insert((0.0, 0));
                            e.0 += v;
                            e.1 += 1;
                        }
                    }
                    for (fi, (_, _, fc)) in col_fcs.iter().enumerate() {
                        for (bin_i, (s, c)) in &sums[fi] {
                            channels.push((
                                Channel {
                                    z: 0.0,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch: *bin_i as f64 * dt,
                                    station_code: None,
                                    position: position.clone(),
                                    name: series_name(fc),
                                    value: s / *c as f64,
                                },
                                (*fc).clone(),
                            ));
                        }
                    }
                } else {
                    for line in lines {
                        let (epoch, vals, row_pos) = row_vals(line);
                        let Some(epoch) = epoch else { continue };
                        let Some(row_pos) = row_pos else { continue };
                        let row_tau: Option<f64> =
                            match tau_col {
                                None => None,
                                Some(idx) => {
                                    match line.split_whitespace().nth(idx).and_then(|s| {
                                        s.trim().trim_matches('"').parse::<f64>().ok()
                                    }) {
                                        Some(t) if t > 0.0 => Some(t),
                                        Some(_) => continue,
                                        None => None,
                                    }
                                }
                            };
                        for (fi, val) in vals {
                            let (_, _, fc) = col_fcs[fi];
                            let mut eff_fc = (*fc).clone();
                            if let Some(t) = row_tau {
                                eff_fc.tau = t;
                            }
                            channels.push((
                                Channel {
                                    z: 0.0,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch,
                                    station_code: None,
                                    position: row_pos.clone(),
                                    name: series_name(fc),
                                    value: val,
                                },
                                eff_fc,
                            ));
                        }
                    }
                }
            }
            Extract::KeplerMap {
                arr_path,
                a_key,
                e_key,
                i_key,
                om_key,
                w_key,
                ma_key,
                epoch_key,
                q_key,
                tp_key,
                fields,
            } => {
                if let Some(ref j) = parsed_json
                    && let Some(JsonVal::Arr(arr)) = jpath_val(j, arr_path)
                {
                    let jd_now = tdb_to_jd(now);
                    for v in arr.iter() {
                        let (Some(e_val), Some(i_val), Some(om_val), Some(w_val)) = (
                            jpath(v, e_key),
                            jpath(v, i_key),
                            jpath(v, om_key),
                            jpath(v, w_key),
                        ) else {
                            continue;
                        };
                        if !(0.0..1.0).contains(&e_val) {
                            continue;
                        }
                        let (Some(epoch_val),) = (jpath(v, epoch_key),) else {
                            continue;
                        };
                        let a_au = if !a_key.is_empty() {
                            match jpath(v, a_key) {
                                Some(a) if a > 0.0 => a,
                                _ => continue,
                            }
                        } else if !q_key.is_empty() {
                            match jpath(v, q_key) {
                                Some(q) if q > 0.0 => q / (1.0 - e_val),
                                _ => continue,
                            }
                        } else {
                            continue;
                        };
                        let ma_deg = if !ma_key.is_empty() {
                            match jpath(v, ma_key) {
                                Some(m) => m,
                                None => continue,
                            }
                        } else if !tp_key.is_empty() {
                            let Some(tp) = jpath(v, tp_key) else {
                                continue;
                            };
                            let n_deg_day = GAUSS_K / (a_au * a_au * a_au).sqrt()
                                * (180.0 / std::f64::consts::PI);
                            n_deg_day * (epoch_val - tp)
                        } else {
                            continue;
                        };
                        let (p, vel) = match crate::kepler::elements_to_icrs_state(
                            &crate::kepler::KeplerElements {
                                a_au,
                                e: e_val,
                                incl_deg: i_val,
                                node_deg: om_val,
                                peri_deg: w_val,
                                ma_deg,
                                epoch_jd: epoch_val,
                                t_jd: jd_now,
                            },
                        ) {
                            Some(st) => st,
                            None => continue,
                        };
                        for fc in fields {
                            let mut raw = jpath(v, &fc.key);
                            let mut transformed = false;
                            if let Some(ref mag_key) = src.flux_from_mag
                                && fc.key == *mag_key
                            {
                                raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                transformed = true;
                            }
                            let val = match raw {
                                Some(vv) => vv,
                                None => continue,
                            };
                            if !val.is_finite() {
                                continue;
                            }
                            let mut eff_fc = (*fc).clone();
                            if transformed {
                                eff_fc.unit.clear();
                            }
                            channels.push((
                                Channel {
                                    z: 0.0,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch: now,
                                    station_code: None,
                                    position: Position::StateVector {
                                        p,
                                        v: vel,
                                        track: false,
                                    },
                                    name: fc.name.clone(),
                                    value: val,
                                },
                                eff_fc,
                            ));
                        }
                    }
                }
            }
            Extract::CelestialMap {
                arr_path,
                ra_key,
                dec_key,
                dist_key,
                dist_scale,
                plx_key,
                z_key,
                pmra_key,
                pmdec_key,
                rv_key,
                rv_scale,
                epoch_key,
                epoch_mjd,
                fields,
                tau_key,
            } => {
                let default_epoch = if let Some(e) = src.catalog_epoch {
                    e
                } else {
                    now
                };
                if let Some(ref j) = parsed_json
                    && let Some(JsonVal::Arr(arr)) = jpath_val(j, arr_path)
                {
                    for v in arr.iter() {
                        let (Some(ra_deg), Some(dec_deg)) = (jpath(v, ra_key), jpath(v, dec_key))
                        else {
                            continue;
                        };
                        let dist_scaled = |v: &JsonVal| -> Option<f64> {
                            let scale = (*dist_scale)?;
                            if dist_key.is_empty() {
                                return None;
                            }
                            match jpath(v, dist_key) {
                                Some(dd) if dd.is_finite() && dd > 0.0 => Some(dd * scale),
                                _ => None,
                            }
                        };
                        let d = if !plx_key.is_empty() {
                            match jpath(v, plx_key) {
                                Some(plx) if plx.is_finite() && plx > 0.0 => {
                                    PARSEC_M * 1000.0 / plx
                                }
                                _ => {
                                    if !z_key.is_empty() {
                                        match jpath(v, z_key) {
                                            Some(z) if z.is_finite() && z > 0.0 => {
                                                z * C_LIGHT / HUBBLE_H0
                                            }
                                            _ => match dist_scaled(v) {
                                                Some(dd) => dd,
                                                None => continue,
                                            },
                                        }
                                    } else {
                                        match dist_scaled(v) {
                                            Some(dd) => dd,
                                            None => continue,
                                        }
                                    }
                                }
                            }
                        } else if !dist_key.is_empty() {
                            match dist_scaled(v) {
                                Some(dd) => dd,
                                None => {
                                    if !z_key.is_empty() {
                                        match jpath(v, z_key) {
                                            Some(z) if z.is_finite() && z > 0.0 => {
                                                z * C_LIGHT / HUBBLE_H0
                                            }
                                            _ => continue,
                                        }
                                    } else {
                                        continue;
                                    }
                                }
                            }
                        } else if !z_key.is_empty() {
                            match jpath(v, z_key) {
                                Some(z) if z.is_finite() && z > 0.0 => z * C_LIGHT / HUBBLE_H0,
                                _ => continue,
                            }
                        } else {
                            continue;
                        };
                        let zval = if z_key.is_empty() {
                            0.0
                        } else {
                            match jpath(v, z_key) {
                                Some(z) if z.is_finite() && z > 0.0 => z,
                                _ => continue,
                            }
                        };
                        let ra = ra_deg.to_radians();
                        let dec = dec_deg.to_radians();
                        let (sa, ca) = ra.sin_cos();
                        let (sd, cd) = dec.sin_cos();
                        let p_hat = [cd * ca, cd * sa, sd];
                        let p = [p_hat[0] * d, p_hat[1] * d, p_hat[2] * d];
                        let mu_a = if pmra_key.is_empty() {
                            None
                        } else {
                            jpath(v, pmra_key)
                                .filter(|x| x.is_finite())
                                .map(|v| v * MAS_YR_TO_RAD_S)
                        };
                        let mu_d = if pmdec_key.is_empty() {
                            None
                        } else {
                            jpath(v, pmdec_key)
                                .filter(|x| x.is_finite())
                                .map(|v| v * MAS_YR_TO_RAD_S)
                        };
                        let vr = if rv_key.is_empty() {
                            None
                        } else {
                            match rv_scale {
                                Some(scale) => jpath(v, rv_key)
                                    .filter(|x| x.is_finite())
                                    .map(|v| v * scale),
                                None => None,
                            }
                        };
                        let a_hat = [-sa, ca, 0.0];
                        let d_hat = [-sd * ca, -sd * sa, cd];
                        let vel = [
                            d * (mu_a.map_or(0.0, |m| m * a_hat[0])
                                + mu_d.map_or(0.0, |m| m * d_hat[0]))
                                + vr.map_or(0.0, |v| v * p_hat[0]),
                            d * (mu_a.map_or(0.0, |m| m * a_hat[1])
                                + mu_d.map_or(0.0, |m| m * d_hat[1]))
                                + vr.map_or(0.0, |v| v * p_hat[1]),
                            d * (mu_a.map_or(0.0, |m| m * a_hat[2])
                                + mu_d.map_or(0.0, |m| m * d_hat[2]))
                                + vr.map_or(0.0, |v| v * p_hat[2]),
                        ];
                        let sample_epoch = if !epoch_key.is_empty() {
                            match jpath(v, epoch_key) {
                                Some(v) if *epoch_mjd => match crate::maxi::mjd_to_tdb(v, lsk) {
                                    Some(t) => t,
                                    None => continue,
                                },
                                Some(v) => v,
                                None => continue,
                            }
                        } else {
                            default_epoch
                        };
                        let row_tau: Option<f64> = if tau_key.is_empty() {
                            None
                        } else {
                            match jpath(v, tau_key) {
                                Some(t) if t > 0.0 => Some(t),
                                Some(_) => continue,
                                None => None,
                            }
                        };
                        for fc in fields {
                            let mut raw: Option<f64> = jpath(v, &fc.key);
                            let mut transformed = false;
                            if let Some((op, key_b)) = &fc.fold {
                                raw = fold_value(raw, jpath(v, key_b), *op);
                            } else if let Some(ref mag_field) = src.abs_mag_from {
                                if fc.name == *mag_field {
                                    raw = raw.map(|v| {
                                        let dist_pc = d / PARSEC_M;
                                        let abs_m = v - 5.0 * (dist_pc / 10.0).log10();
                                        10.0f64.powf(-0.4 * abs_m)
                                    });
                                    transformed = true;
                                }
                            } else if let Some(ref mag_key) = src.flux_from_mag
                                && fc.key == *mag_key
                            {
                                raw = raw.map(|r| 10.0f64.powf(-0.4 * r));
                                transformed = true;
                            }
                            let val = match raw {
                                Some(vv) => vv,
                                None => continue,
                            };
                            if !val.is_finite() {
                                continue;
                            }
                            let mut eff_fc = (*fc).clone();
                            if transformed {
                                eff_fc.unit.clear();
                            }
                            if let Some(t) = row_tau {
                                eff_fc.tau = t;
                            }
                            channels.push((
                                Channel {
                                    z: zval,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch: sample_epoch,
                                    station_code: None,
                                    position: Position::StateVector {
                                        p,
                                        v: vel,
                                        track: false,
                                    },
                                    name: fc.name.clone(),
                                    value: val,
                                },
                                eff_fc,
                            ));
                        }
                    }
                }
            }
            Extract::GeojsonEvents {
                mag_key,
                min_mag,
                outputs,
                tau,
                mag_type_key,
                ..
            } => {
                if outputs.len() >= 2
                    && let Some(ref j) = parsed_json
                    && let JsonVal::Obj(root) = j
                    && let Some(JsonVal::Arr(features)) = root.get("features")
                {
                    for feat in features {
                        if let JsonVal::Obj(f) = feat {
                            let mut elo = 0.0;
                            let mut ela = 0.0;
                            let mut ed = 0.0;
                            let mut mag: Option<f64> = None;
                            let mut valid = false;
                            if let Some(JsonVal::Obj(geom)) = f.get("geometry")
                                && let Some(JsonVal::Arr(c)) = geom.get("coordinates")
                                && c.len() >= 3
                            {
                                if let JsonVal::Num(n) = c[0] {
                                    elo = n;
                                }
                                if let JsonVal::Num(n) = c[1] {
                                    ela = n;
                                }
                                if let JsonVal::Num(n) = c[2] {
                                    ed = n;
                                }
                                valid = true;
                            }
                            if valid && let Some(props) = f.get("properties") {
                                if let Some(m) = jnum(props, mag_key)
                                    && m.is_finite()
                                {
                                    mag = Some(m);
                                }
                                if !mag_type_key.is_empty()
                                    && let Some(t) = jstr(props, mag_type_key)
                                    && !is_moment_magnitude(&t)
                                {
                                    continue;
                                }
                            }
                            if let Some(mag) = mag
                                && mag >= *min_mag
                            {
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch: now,
                                        station_code: None,
                                        position: Position::Surface {
                                            body_name: frame_body_name(&src.frame()),
                                            lat: ela,
                                            lon: elo,
                                            alt: -ed * 1000.0,
                                        },
                                        name: outputs[0].clone(),
                                        value: mag,
                                    },
                                    FieldConfig {
                                        key: outputs[0].clone(),
                                        name: outputs[0].clone(),
                                        band_id: None,
                                        tau: *tau,
                                        tau_src: crate::archivar::types::TauSource::Measured,
                                        unit: "Mw".to_string(),
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        fold: None,
                                        aperture: Aperture::None,
                                    },
                                ));
                                channels.push((
                                    Channel {
                                        z: 0.0,
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        epoch: now,
                                        station_code: None,
                                        position: Position::Surface {
                                            body_name: frame_body_name(&src.frame()),
                                            lat: ela,
                                            lon: elo,
                                            alt: -ed * 1000.0,
                                        },
                                        name: outputs[1].clone(),
                                        value: ed * 1000.0,
                                    },
                                    FieldConfig {
                                        key: outputs[1].clone(),
                                        name: outputs[1].clone(),
                                        band_id: None,
                                        tau: *tau,
                                        tau_src: crate::archivar::types::TauSource::Measured,
                                        unit: String::new(),
                                        freq: 0.0,
                                        bin_width: 0.0,
                                        fold: None,
                                        aperture: Aperture::None,
                                    },
                                ));
                            }
                        }
                    }
                }
            }
            Extract::QuakeMlEvents { outputs, tau, .. } => {
                if outputs.len() >= 2 {
                    for ev in crate::archivar::quakeml::parse_quakeml(body) {
                        let Some(epoch) = lsk.unix_to_tdb(ev.time) else {
                            continue;
                        };
                        let position = Position::Surface {
                            body_name: frame_body_name(&src.frame()),
                            lat: ev.lat,
                            lon: ev.lon,
                            alt: 0.0,
                        };
                        if let Some(m0) = ev.scalar_moment_nm {
                            channels.push((
                                Channel {
                                    z: ev.depth_km,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch,
                                    station_code: None,
                                    position: position.clone(),
                                    name: outputs[0].clone(),
                                    value: m0,
                                },
                                FieldConfig {
                                    key: outputs[0].clone(),
                                    name: outputs[0].clone(),
                                    band_id: None,
                                    tau: *tau,
                                    tau_src: crate::archivar::types::TauSource::Measured,
                                    unit: "N m".to_string(),
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    fold: None,
                                    aperture: Aperture::None,
                                },
                            ));
                        }
                        let mww = match ev.mag_type.as_deref() {
                            Some(t) if is_moment_magnitude(t) => ev.magnitude,
                            _ => None,
                        };
                        if let Some(mww) = mww {
                            channels.push((
                                Channel {
                                    z: ev.depth_km,
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    epoch,
                                    position,
                                    station_code: src.station_code.clone(),
                                    name: outputs[1].clone(),
                                    value: mww,
                                },
                                FieldConfig {
                                    key: outputs[1].clone(),
                                    name: outputs[1].clone(),
                                    band_id: None,
                                    tau: *tau,
                                    tau_src: crate::archivar::types::TauSource::Measured,
                                    unit: "Mw".to_string(),
                                    freq: 0.0,
                                    bin_width: 0.0,
                                    fold: None,
                                    aperture: Aperture::None,
                                },
                            ));
                        }
                    }
                }
            }
            Extract::Hapi(pairs) => {
                if let Some(ref j) = parsed_json
                    && let JsonVal::Obj(root) = j
                    && let Some(JsonVal::Arr(data)) = root.get("data")
                {
                    let mut col: HashMap<String, usize> = HashMap::new();
                    let mut fill_of: HashMap<String, f64> = HashMap::new();
                    let mut size_of: HashMap<String, usize> = HashMap::new();
                    let mut has_params = false;
                    if let Some(JsonVal::Arr(params)) = root.get("parameters") {
                        for (i, p) in params.iter().enumerate() {
                            if let JsonVal::Obj(po) = p
                                && let Some(JsonVal::Str(nn)) = po.get("name")
                            {
                                col.insert(nn.clone(), i);
                                has_params = true;
                                if let Some(fv) = po.get("fill").and_then(scalar_of) {
                                    fill_of.insert(nn.clone(), fv);
                                }
                                if let Some(sz) = po.get("size").and_then(hapi_size_elements) {
                                    size_of.insert(nn.clone(), sz);
                                }
                            }
                        }
                    }
                    for (k, v) in &src.hapi_fill {
                        fill_of.entry(k.clone()).or_insert(*v);
                    }
                    if !has_params {
                        if pairs.len() == 1
                            && !pairs[0].0.contains(".")
                            && !pairs[0].1.starts_with("@")
                        {
                            if let Some(JsonVal::Arr(row)) = data.last()
                                && let Some(val) = row.last().and_then(scalar_of)
                                && fill_of.get(pairs[0].0.as_str()).is_none_or(|&f| val != f)
                            {
                                extracted.insert(pairs[0].1.clone(), val);
                            }
                            continue;
                        }
                        let mut next_col = 0usize;
                        for (param, _) in pairs.iter() {
                            let base = param.split('.').next().unwrap_or(param);
                            if !col.contains_key(base) {
                                next_col += 1;
                                col.insert(base.to_string(), next_col);
                            }
                        }
                    }
                    let pos_feed = pairs
                        .iter()
                        .any(|(_, name)| matches!(name.as_str(), "@lat" | "@lon" | "@alt"));
                    if pos_feed {
                        let body_name = frame_body_name(&src.frame());
                        let lat_idx = pairs
                            .iter()
                            .find(|entry| entry.1 == "@lat")
                            .and_then(|(param, _)| col.get(param.as_str()).copied());
                        let lon_idx = pairs
                            .iter()
                            .find(|entry| entry.1 == "@lon")
                            .and_then(|(param, _)| col.get(param.as_str()).copied());
                        let alt_idx = pairs
                            .iter()
                            .find(|entry| entry.1 == "@alt")
                            .and_then(|(param, _)| col.get(param.as_str()).copied());
                        let row_ctx = HapiRowCtx {
                            col: &col,
                            fill_of: &fill_of,
                            size_of: &size_of,
                            lat_idx,
                            lon_idx,
                            alt_idx,
                            body_name: &body_name,
                        };
                        for row_val in data {
                            let JsonVal::Arr(row) = row_val else {
                                continue;
                            };
                            let epoch = series_epoch_of(row_val, lsk).unwrap_or(now);
                            hapi_emit_row(
                                row,
                                pairs,
                                effective_extracts,
                                &row_ctx,
                                epoch,
                                &mut channels,
                            );
                        }
                    } else if let Some(last_row) = data.last()
                        && let JsonVal::Arr(row) = last_row
                    {
                        for (param, name) in pairs {
                            if let Some(base) = param.strip_suffix(".<i>") {
                                let Some(&idx) = col.get(base) else {
                                    continue;
                                };
                                let Some(&size) = size_of.get(base) else {
                                    continue;
                                };
                                let Some(fc) = hapi_family_field(effective_extracts, name) else {
                                    continue;
                                };
                                let fill = fill_of.get(base).copied();
                                for i in 0..size {
                                    let Some(JsonVal::Arr(a)) = row.get(idx) else {
                                        break;
                                    };
                                    let Some(val) = a.get(i).and_then(scalar_of) else {
                                        continue;
                                    };
                                    if fill.is_some_and(|f| val == f) {
                                        continue;
                                    }
                                    let key_i = hapi_level_key(fc, i);
                                    let mut eff_fc = fc.clone();
                                    eff_fc.key = key_i.clone();
                                    channels.push((
                                        Channel {
                                            z: 0.0,
                                            freq: 0.0,
                                            bin_width: 0.0,
                                            epoch: now,
                                            station_code: None,
                                            position: Position::Source,
                                            name: key_i,
                                            value: val,
                                        },
                                        eff_fc,
                                    ));
                                }
                                continue;
                            }
                            let (base, comp) = match param.rfind('.') {
                                Some(dot)
                                    if param[dot + 1..].chars().all(|c| c.is_ascii_digit()) =>
                                {
                                    (&param[..dot], param[dot + 1..].parse::<usize>().ok())
                                }
                                _ => (param.as_str(), None),
                            };
                            if let Some(&idx) = col.get(base) {
                                let v = match comp {
                                    Some(i) => row.get(idx).and_then(|cell| {
                                        if let JsonVal::Arr(a) = cell {
                                            a.get(i).and_then(scalar_of)
                                        } else {
                                            None
                                        }
                                    }),
                                    None => row.get(idx).and_then(scalar_of),
                                };
                                if let Some(val) = v
                                    && fill_of.get(base).is_none_or(|&f| val != f)
                                {
                                    extracted.insert(name.clone(), val);
                                }
                            }
                        }
                    }
                }
            }
            Extract::Alerce(_) => {}
            Extract::Volume { .. } => {}
        }
    }
    if !extracted.is_empty() {
        for (name, val) in &extracted {
            let fc = effective_extracts.iter().find_map(|ext| match ext {
                Extract::Field(fc)
                | Extract::First(fc, _)
                | Extract::Last(fc, _)
                | Extract::Count(fc)
                | Extract::LastRow(fc)
                | Extract::ObjLast(fc)
                | Extract::Path(fc)
                | Extract::Deep(fc)
                | Extract::Regex(fc) => {
                    if fc.name == *name {
                        Some(fc)
                    } else {
                        None
                    }
                }
                _ => None,
            });
            if let Some(fc) = fc {
                let mut raw = Some(*val);
                let mut transformed = false;
                if let Some(ref mag_key) = src.flux_from_mag
                    && fc.key == *mag_key
                {
                    raw = raw.map(|v| 10.0f64.powf(-0.4 * v));
                    transformed = true;
                }
                let val = match raw {
                    Some(v) => v,
                    None => continue,
                };
                if !val.is_finite() {
                    continue;
                }
                let mut eff_fc = fc.clone();
                if transformed {
                    eff_fc.unit.clear();
                }
                channels.push((
                    Channel {
                        z: 0.0,
                        freq: 0.0,
                        bin_width: 0.0,
                        epoch: now,
                        station_code: None,
                        position: Position::Source,
                        name: fc.name.clone(),
                        value: val,
                    },
                    eff_fc,
                ));
            }
        }
    }
    if channels.is_empty()
        && let Some(fallback) = named_or_series_channels(src, body, lsk)
    {
        channels = fallback;
    }
    channels.retain(|(c, _)| c.value.is_finite());
    if let Some((from, until)) = src.window {
        channels.retain(|(c, _)| {
            lsk.tdb_to_unix(c.epoch)
                .map(|u| u >= from && u <= until)
                .unwrap_or(false)
        });
    }
    ExtractResult::Measurements(channels)
}

pub fn extract(src: &SourceConfig, body: &str, now: f64, lsk: &LeapSeconds) -> ExtractResult {
    let mut resolved = src.clone();
    crate::archivar::membrane::resolve_field_configs(&mut resolved);
    let src = &resolved;
    let mut result = extract_raw(src, body, now, lsk);
    match &mut result {
        ExtractResult::Measurements(channels) | ExtractResult::WithEphemeris(channels, _) => {
            for (channel, _) in channels.iter_mut() {
                channel.station_code = src.station_code.clone();
            }
        }
    }
    result
}

const INSTANT_TIME_KEYS: [&str; 6] = ["time_tag", "time", "timestamp", "epoch", "t", "date"];

fn instant_of(v: &JsonVal, lsk: &LeapSeconds) -> Option<f64> {
    match v {
        JsonVal::Str(s) => parse_iso_tdb(s, lsk),
        JsonVal::Num(n) => lsk.unix_to_tdb(*n),
        _ => None,
    }
}

pub fn series_epoch_of(el: &JsonVal, lsk: &LeapSeconds) -> Option<f64> {
    match el {
        JsonVal::Obj(map) => {
            for k in INSTANT_TIME_KEYS {
                if let Some(v) = map.get(k)
                    && let Some(t) = instant_of(v, lsk)
                {
                    return Some(t);
                }
            }
            for (k, v) in map {
                if k.to_lowercase().contains("avg") || !is_time_key(k) {
                    continue;
                }
                if let Some(t) = instant_of(v, lsk) {
                    return Some(t);
                }
            }
            None
        }
        JsonVal::Arr(row) => {
            let first = row.first()?;
            instant_of(first, lsk)
        }
        _ => None,
    }
}

pub fn is_time_key(k: &str) -> bool {
    let kl = k.to_lowercase();
    kl == "time"
        || kl == "time_tag"
        || kl == "timestamp"
        || kl == "epoch"
        || kl == "t"
        || kl == "date"
        || kl.contains("time")
        || kl.contains("date")
}

fn hapi_csv_body(src: &SourceConfig, body: &str) -> Option<JsonVal> {
    if parse_json(body).is_some() {
        return None;
    }
    let names = hapi_csv::csv_header_fields(body).or_else(|| {
        let mut names = vec!["time".to_string()];
        for ext in &src.extracts {
            if let Extract::Hapi(pairs) = ext {
                for (param, _) in pairs {
                    names.push(param.split('.').next().unwrap_or(param).to_string());
                }
            }
        }
        (names.len() > 1).then_some(names)
    })?;
    hapi_csv::csv_envelope(body, &names, None)
}

pub fn extract_series(src: &SourceConfig, body: &str, lsk: &LeapSeconds) -> Vec<(f64, f64)> {
    let mut resolved = src.clone();
    crate::archivar::membrane::resolve_field_configs(&mut resolved);
    let src = &resolved;
    let parsed = match src.format.as_str() {
        "votable" => votable_to_json(body),
        "html" => html_to_json(body),
        "tap" => tap_body_to_json(&src.url, body),
        _ => parse_json(body),
    };
    let parsed = match parsed {
        Some(j) => Some(j),
        None if src.extracts.iter().any(|e| matches!(e, Extract::Hapi(_)))
            && matches!(src.format.as_str(), "csv" | "" | "json" | "universal") =>
        {
            hapi_csv_body(src, body)
        }
        other => other,
    };
    let Some(ref j) = parsed else {
        return Vec::new();
    };
    let mut out: Vec<(f64, f64)> = Vec::new();
    for ext in &src.extracts {
        match ext {
            Extract::First(fc, filter) => {
                let JsonVal::Arr(elements) = j else {
                    continue;
                };
                for el in elements {
                    if let Some((fk, fv)) = filter
                        && !row_matches(el, fk, fv)
                    {
                        continue;
                    }
                    let raw = match el {
                        JsonVal::Obj(map) => map.get(&fc.key).and_then(scalar_of),
                        JsonVal::Arr(row) => {
                            if let Ok(idx) = fc.key.parse::<usize>() {
                                row.get(idx).and_then(scalar_of)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    let (Some(raw), Some(epoch)) = (raw, series_epoch_of(el, lsk)) else {
                        continue;
                    };
                    let Some(val) = convert_to_si(raw, &fc.unit) else {
                        register_unconverted_unit(&fc.unit, &fc.name);
                        continue;
                    };
                    if val.is_finite() {
                        out.push((epoch, val));
                    }
                }
            }
            Extract::Last(fc, filter) => {
                let JsonVal::Arr(elements) = j else {
                    continue;
                };
                for el in elements {
                    if let Some((fk, fv)) = filter
                        && !row_matches(el, fk, fv)
                    {
                        continue;
                    }
                    let raw = match el {
                        JsonVal::Obj(map) => map.get(&fc.key).and_then(scalar_of),
                        JsonVal::Arr(row) => {
                            if let Ok(idx) = fc.key.parse::<usize>() {
                                row.get(idx).and_then(scalar_of)
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    let (Some(raw), Some(epoch)) = (raw, series_epoch_of(el, lsk)) else {
                        continue;
                    };
                    let Some(val) = convert_to_si(raw, &fc.unit) else {
                        register_unconverted_unit(&fc.unit, &fc.name);
                        continue;
                    };
                    if val.is_finite() {
                        out.push((epoch, val));
                    }
                }
            }
            Extract::Path(fc) => {
                let JsonVal::Arr(elements) = j else {
                    continue;
                };
                for el in elements {
                    let raw = jpath(el, &fc.key);
                    let (Some(raw), Some(epoch)) = (raw, series_epoch_of(el, lsk)) else {
                        continue;
                    };
                    let Some(val) = convert_to_si(raw, &fc.unit) else {
                        register_unconverted_unit(&fc.unit, &fc.name);
                        continue;
                    };
                    if val.is_finite() {
                        out.push((epoch, val));
                    }
                }
            }
            Extract::Hapi(pairs) => {
                let JsonVal::Obj(root) = j else {
                    continue;
                };
                let Some(JsonVal::Arr(data)) = root.get("data") else {
                    continue;
                };
                let mut col: HashMap<String, usize> = HashMap::new();
                let mut fill_of: HashMap<String, f64> = HashMap::new();
                if let Some(JsonVal::Arr(params)) = root.get("parameters") {
                    for (i, p) in params.iter().enumerate() {
                        if let JsonVal::Obj(po) = p
                            && let Some(JsonVal::Str(nn)) = po.get("name")
                        {
                            col.insert(nn.clone(), i);
                            if let Some(fv) = po.get("fill").and_then(scalar_of) {
                                fill_of.insert(nn.clone(), fv);
                            }
                        }
                    }
                }
                for (k, v) in &src.hapi_fill {
                    fill_of.entry(k.clone()).or_insert(*v);
                }
                if col.is_empty() {
                    let mut next_col = 0usize;
                    for (param, _) in pairs.iter() {
                        let base = param.split('.').next().unwrap_or(param);
                        if !col.contains_key(base) {
                            next_col += 1;
                            col.insert(base.to_string(), next_col);
                        }
                    }
                }
                for row in data {
                    let JsonVal::Arr(cells) = row else {
                        continue;
                    };
                    let Some(epoch) = series_epoch_of(row, lsk) else {
                        continue;
                    };
                    for (param, name) in pairs {
                        let (base, comp) = match param.rfind('.') {
                            Some(dot) if param[dot + 1..].chars().all(|c| c.is_ascii_digit()) => {
                                (&param[..dot], param[dot + 1..].parse::<usize>().ok())
                            }
                            _ => (param.as_str(), None),
                        };
                        let Some(&idx) = col.get(base) else {
                            continue;
                        };
                        let v = match comp {
                            Some(i) => cells.get(idx).and_then(|cell| {
                                if let JsonVal::Arr(a) = cell {
                                    a.get(i).and_then(scalar_of)
                                } else {
                                    None
                                }
                            }),
                            None => cells.get(idx).and_then(scalar_of),
                        };
                        let Some(raw) = v else {
                            continue;
                        };
                        if fill_of.get(base).is_some_and(|&f| raw == f) {
                            continue;
                        }
                        let Some(fc) = src.extracts.iter().find_map(|e| match e {
                            Extract::Field(fc) if fc.name == *name => Some(fc),
                            _ => None,
                        }) else {
                            continue;
                        };
                        let Some(val) = convert_to_si(raw, &fc.unit) else {
                            register_unconverted_unit(&fc.unit, &fc.name);
                            continue;
                        };
                        if val.is_finite() {
                            out.push((epoch, val));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod votable_tests {
    use super::*;

    #[test]
    fn votable_tabledata_reads_fields_and_rows() {
        let body = r#"<?xml version="1.0"?>
<VOTABLE version="1.3"><RESOURCE><TABLE>
<FIELD name="ra" datatype="double" unit="deg"/>
<FIELD name="dec" datatype="double" unit="deg"/>
<FIELD name="flux" datatype="float" unit="Jy"/>
<DATA><TABLEDATA>
<TR><TD>10.5</TD><TD>41.0</TD><TD>0.25</TD></TR>
<TR><TD>10.6</TD><TD>40.9</TD><TD/></TR>
</TABLEDATA></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        let json = votable_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(jnum(&rows[0], "ra"), Some(10.5));
        assert_eq!(jnum(&rows[0], "flux"), Some(0.25));
        assert_eq!(jnum(&rows[1], "dec"), Some(40.9));
        assert_eq!(jnum(&rows[1], "flux"), None);
    }

    #[test]
    fn tap_format_reads_the_url_parameter() {
        assert_eq!(
            tap_format("http://x/sync?REQUEST=doQuery&FORMAT=votable&QUERY=Q").as_deref(),
            Some("votable")
        );
        assert_eq!(
            tap_format("http://x/sync?FORMAT=CSV").as_deref(),
            Some("csv")
        );
        assert_eq!(
            tap_format("http://x/sync?FORMAT=votable/td").as_deref(),
            Some("votable/td")
        );
        assert_eq!(tap_format("http://x/sync?REQUEST=doQuery").as_deref(), None);
    }

    #[test]
    fn votable_without_tabledata_is_none() {
        let body = r#"<VOTABLE><RESOURCE><TABLE><FIELD name="ra"/><DATA><BINARY/></DATA></TABLE></RESOURCE></VOTABLE>"#;
        assert!(votable_to_json(body).is_none());
    }

    #[test]
    fn votable_escaped_string_cell_reads() {
        let body = r#"<VOTABLE><RESOURCE><TABLE><FIELD name="name"/><DATA><TABLEDATA><TR><TD>a&amp;b</TD></TR></TABLEDATA></DATA></TABLE></RESOURCE></VOTABLE>"#;
        let json = votable_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        match &rows[0] {
            JsonVal::Obj(m) => match m.get("name") {
                Some(JsonVal::Str(s)) => assert_eq!(s, "a&b"),
                other => panic!("name is not the escaped string: {other:?}"),
            },
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn votable_alma_obscore_body_reads() {
        let body = r#"<?xml version="1.0" encoding="UTF-8"?>
<VOTABLE xmlns="http://www.ivoa.net/xml/VOTable/v1.3" version="1.4">
  <RESOURCE type="results">
    <INFO name="QUERY_STATUS" value="OK" />
    <TABLE>
      <FIELD name="s_ra" datatype="double" ucd="pos.eq.ra" unit="deg" utype="obscore:Char.SpatialAxis.Coverage.Location.Coord.Position2D.Value2.C1" xtype="adql:DOUBLE">
        <DESCRIPTION>RA of central coordinates</DESCRIPTION>
      </FIELD>
      <FIELD name="s_dec" datatype="double" ucd="pos.eq.dec" unit="deg" utype="obscore:Char.SpatialAxis.Coverage.Location.Coord.Position2D.Value2.C2" xtype="adql:DOUBLE">
        <DESCRIPTION>DEC of central coordinates</DESCRIPTION>
      </FIELD>
      <FIELD name="target_name" datatype="char" arraysize="256*" ucd="meta.id;src" utype="obscore:Target.Name">
        <DESCRIPTION>name of intended target</DESCRIPTION>
      </FIELD>
      <FIELD name="proposal_id" datatype="char" arraysize="64*" ucd="meta.id;obs.proposal" utype="obscore:Provenance.Proposal.identifier">
        <DESCRIPTION>Identifier of proposal to which NO observation belongs.</DESCRIPTION>
      </FIELD>
      <DATA>
        <TABLEDATA>
          <TR>
            <TD>359.85821666667465</TD>
            <TD>0.7214125000000109</TD>
            <TD>RGALX360p01MPAID056552</TD>
            <TD>2022.1.01515.S</TD>
          </TR>
          <TR>
            <TD>1.5578874999698953</TD>
            <TD>-6.393148611111178</TD>
            <TD>J0006-0623</TD>
            <TD>2025.1.01024.S</TD>
          </TR>
        </TABLEDATA>
      </DATA>
    </TABLE>
  </RESOURCE>
</VOTABLE>"#;
        let json = votable_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(jnum(&rows[0], "s_ra"), Some(359.85821666667465));
        assert_eq!(jnum(&rows[1], "s_dec"), Some(-6.393148611111178));
        assert_eq!(
            jstr(&rows[0], "target_name").as_deref(),
            Some("RGALX360p01MPAID056552")
        );
        assert_eq!(
            jstr(&rows[1], "proposal_id").as_deref(),
            Some("2025.1.01024.S")
        );
        assert_eq!(jnum(&rows[0], "target_name"), None);
    }

    #[test]
    fn base64_decoder_reads_rfc4648_vectors() {
        assert_eq!(base64_decode("").unwrap(), Vec::<u8>::new());
        assert_eq!(base64_decode("TQ==").unwrap(), b"M".to_vec());
        assert_eq!(base64_decode("TWE=").unwrap(), b"Ma".to_vec());
        assert_eq!(base64_decode("TWFu").unwrap(), b"Man".to_vec());
        assert_eq!(base64_decode("ACo=").unwrap(), vec![0x00, 0x2A]);
        assert_eq!(base64_decode("Kg==").unwrap(), vec![0x2A]);
        assert_eq!(base64_decode("TWFu\n").unwrap(), b"Man".to_vec());
        assert!(base64_decode("TQ=").is_none());
        assert!(base64_decode("T=Q=").is_none());
        assert!(base64_decode("TWFu!").is_none());
        assert!(base64_decode("====").is_none());
    }

    fn binary_fields() -> Vec<VotField> {
        vec![
            VotField {
                name: "ra".to_string(),
                kind: VotKind::Float,
                elem_bytes: 8,
                shape: VotShape::Scalar,
            },
            VotField {
                name: "mag".to_string(),
                kind: VotKind::Float,
                elem_bytes: 4,
                shape: VotShape::Scalar,
            },
            VotField {
                name: "name".to_string(),
                kind: VotKind::Char,
                elem_bytes: 1,
                shape: VotShape::Fixed(8),
            },
            VotField {
                name: "counts".to_string(),
                kind: VotKind::Int,
                elem_bytes: 4,
                shape: VotShape::Fixed(2),
            },
            VotField {
                name: "band".to_string(),
                kind: VotKind::Char,
                elem_bytes: 1,
                shape: VotShape::Variable,
            },
            VotField {
                name: "ok".to_string(),
                kind: VotKind::Bool,
                elem_bytes: 1,
                shape: VotShape::Scalar,
            },
        ]
    }

    #[test]
    fn votable_binary2_rows_read_values_and_omit_null_fields() {
        let fields = binary_fields();
        let mut bytes: Vec<u8> = Vec::new();
        bytes.push(0x48);
        bytes.extend_from_slice(&10.5f64.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"NGC 123\0");
        bytes.extend_from_slice(&1i32.to_be_bytes());
        bytes.extend_from_slice(&2i32.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.push(b'T');
        bytes.push(0x00);
        bytes.extend_from_slice(&(-2.25f64).to_be_bytes());
        bytes.extend_from_slice(&3.5f32.to_be_bytes());
        bytes.extend_from_slice(b"ABCDEFGH");
        bytes.extend_from_slice(&(-7i32).to_be_bytes());
        bytes.extend_from_slice(&9i32.to_be_bytes());
        bytes.extend_from_slice(&3u32.to_be_bytes());
        bytes.extend_from_slice(b"XYZ");
        bytes.push(b'F');
        let json = votable_binary_rows(&bytes, &fields, true).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(jnum(&rows[0], "ra"), Some(10.5));
        assert_eq!(jnum(&rows[1], "ra"), Some(-2.25));
        assert_eq!(jnum(&rows[1], "mag"), Some(3.5));
        assert_eq!(jstr(&rows[0], "name").as_deref(), Some("NGC 123"));
        assert_eq!(jstr(&rows[1], "name").as_deref(), Some("ABCDEFGH"));
        assert_eq!(jstr(&rows[1], "band").as_deref(), Some("XYZ"));
        match &rows[0] {
            JsonVal::Obj(m) => match m.get("ok") {
                Some(JsonVal::Bool(b)) => assert!(b),
                other => panic!("ok is not true: {other:?}"),
            },
            _ => panic!("not an object"),
        }
        match &rows[1] {
            JsonVal::Obj(m) => match m.get("ok") {
                Some(JsonVal::Bool(b)) => assert!(!b),
                other => panic!("ok is not false: {other:?}"),
            },
            _ => panic!("not an object"),
        }
        match &rows[0] {
            JsonVal::Obj(m) => {
                assert!(m.get("mag").is_none());
                assert!(m.get("band").is_none());
            }
            _ => panic!("not an object"),
        }
        match &rows[1] {
            JsonVal::Obj(m) => match m.get("counts") {
                Some(JsonVal::Arr(v)) => {
                    assert_eq!(v.len(), 2);
                    assert_eq!(scalar_of(&v[0]), Some(-7.0));
                    assert_eq!(scalar_of(&v[1]), Some(9.0));
                }
                other => panic!("counts is not a 2-element array: {other:?}"),
            },
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn votable_binary_rows_read_without_flag_bytes() {
        let fields = binary_fields();
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(&10.5f64.to_be_bytes());
        bytes.extend_from_slice(&3.5f32.to_be_bytes());
        bytes.extend_from_slice(b"NGC 123\0");
        bytes.extend_from_slice(&1i32.to_be_bytes());
        bytes.extend_from_slice(&2i32.to_be_bytes());
        bytes.extend_from_slice(&3u32.to_be_bytes());
        bytes.extend_from_slice(b"XYZ");
        bytes.push(b'F');
        let json = votable_binary_rows(&bytes, &fields, false).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jnum(&rows[0], "ra"), Some(10.5));
        assert_eq!(jnum(&rows[0], "mag"), Some(3.5));
        assert_eq!(jstr(&rows[0], "band").as_deref(), Some("XYZ"));
    }

    #[test]
    fn votable_binary2_second_flag_byte_reads() {
        let mut fields = Vec::new();
        for i in 0..9 {
            fields.push(VotField {
                name: format!("c{i}"),
                kind: VotKind::UInt,
                elem_bytes: 1,
                shape: VotShape::Scalar,
            });
        }
        let mut bytes: Vec<u8> = Vec::new();
        bytes.push(0x00);
        bytes.push(0x80);
        for v in 1u8..=9 {
            bytes.push(v);
        }
        let json = votable_binary_rows(&bytes, &fields, true).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 1);
        match &rows[0] {
            JsonVal::Obj(m) => {
                assert_eq!(m.len(), 8);
                assert_eq!(scalar_of(m.get("c7").unwrap()), Some(8.0));
                assert!(m.get("c8").is_none());
            }
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn votable_binary_nan_scalar_is_absent_and_nan_array_element_stays_null() {
        let fields = vec![
            VotField {
                name: "a".to_string(),
                kind: VotKind::Float,
                elem_bytes: 8,
                shape: VotShape::Scalar,
            },
            VotField {
                name: "b".to_string(),
                kind: VotKind::Float,
                elem_bytes: 8,
                shape: VotShape::Fixed(2),
            },
        ];
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(&f64::NAN.to_be_bytes());
        bytes.extend_from_slice(&1.0f64.to_be_bytes());
        bytes.extend_from_slice(&f64::NAN.to_be_bytes());
        let json = votable_binary_rows(&bytes, &fields, false).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        match &rows[0] {
            JsonVal::Obj(m) => {
                assert!(m.get("a").is_none());
                match m.get("b") {
                    Some(JsonVal::Arr(v)) => {
                        assert_eq!(v.len(), 2);
                        assert_eq!(scalar_of(&v[0]), Some(1.0));
                        match &v[1] {
                            JsonVal::Null => {}
                            other => panic!("nan element is not null: {other:?}"),
                        }
                    }
                    other => panic!("b is not an array: {other:?}"),
                }
            }
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn votable_binary2_stream_base64_block_reads_through_votable_to_json() {
        let body = r#"<VOTABLE version="1.4"><RESOURCE><TABLE>
<FIELD name="f0" datatype="unsignedByte"/>
<FIELD name="f1" datatype="unsignedByte"/>
<DATA><BINARY2><STREAM encoding="base64">QCoA</STREAM></BINARY2></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        let json = votable_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 1);
        match &rows[0] {
            JsonVal::Obj(m) => {
                assert_eq!(scalar_of(m.get("f0").unwrap()), Some(42.0));
                assert!(m.get("f1").is_none());
            }
            _ => panic!("not an object"),
        }
    }

    #[test]
    fn votable_binary_stream_base64_block_reads_through_votable_to_json() {
        let body = r#"<VOTABLE version="1.4"><RESOURCE><TABLE>
<FIELD name="f" datatype="unsignedByte"/>
<DATA><BINARY><STREAM encoding="base64">Kg==</STREAM></BINARY></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        let json = votable_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jnum(&rows[0], "f"), Some(42.0));
    }

    #[test]
    fn votable_binary_with_href_stream_is_none() {
        let body = r#"<VOTABLE version="1.4"><RESOURCE><TABLE>
<FIELD name="f" datatype="double"/>
<DATA><BINARY2><STREAM encoding="base64" href="http://x/rows.b64"/></BINARY2></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        assert!(votable_to_json(body).is_none());
    }

    #[test]
    fn votable_binary_unknown_datatype_is_none() {
        let body = r#"<VOTABLE version="1.4"><RESOURCE><TABLE>
<FIELD name="f" datatype="wibble"/>
<DATA><BINARY><STREAM encoding="base64">Kg==</STREAM></BINARY></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        assert!(votable_to_json(body).is_none());
    }

    #[test]
    fn votable_binary_without_stream_is_none() {
        let body = r#"<VOTABLE version="1.4"><RESOURCE><TABLE>
<FIELD name="f" datatype="double"/>
<DATA><BINARY2/></DATA>
</TABLE></RESOURCE></VOTABLE>"#;
        assert!(votable_to_json(body).is_none());
    }
}

#[cfg(test)]
mod html_tests {
    use super::*;

    const AEC_RECENT_LIST: &str = r#"<div id="block-recentearthquakelist">
<table class="desktop-centered">
<thead>
<tr><th>Mag</th>
<th>Earthquake Information</th>
<th>Depth (miles)</th>
</tr></thead>
<tbody id="eqTable"><tr class="even"><td><a id="grey-links" href="/event/aka2026sztdqy">1.9</a></td><td><a id="grey-links" href="/event/aka2026sztdqy">September 24 at 11:38 PM AKDT<br>40 mi NW of Cape Yakataga</a></td><td><a id="grey-links" href="/event/aka2026sztdqy">0</a></td></tr><tr class="odd"><td><a id="grey-links" href="/event/aka2026szqcic">1.9</a></td><td><a id="grey-links" href="/event/aka2026szqcic">September 24 at 10:07 PM AKDT<br>10 mi NW of Central</a></td><td><a id="grey-links" href="/event/aka2026szqcic">1</a></td></tr></tbody>
</table>
</div>"#;

    #[test]
    fn html_recent_list_rows_read() {
        let json = html_to_json(AEC_RECENT_LIST).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 2);
        assert_eq!(jnum(&rows[0], "mag"), Some(1.9));
        assert_eq!(jnum(&rows[0], "depth_miles"), Some(0.0));
        assert_eq!(jnum(&rows[1], "depth_miles"), Some(1.0));
        assert_eq!(
            jstr(&rows[1], "earthquake_information").as_deref(),
            Some("September 24 at 10:07 PM AKDT\n10 mi NW of Central")
        );
    }

    #[test]
    fn html_empty_tbody_is_none() {
        let body = r#"<table class="desktop-centered"><thead><tr><th>Mag</th><th>Earthquake Information</th><th>Depth (miles)</th></tr></thead><tbody id="eqTable"></tbody></table>"#;
        assert!(html_to_json(body).is_none());
    }

    #[test]
    fn html_without_table_is_none() {
        assert!(html_to_json("<html><body>no table</body></html>").is_none());
    }

    #[test]
    fn html_empty_cell_is_null_not_zero() {
        let body = r#"<table><thead><tr><th>Mag</th><th>Note</th></tr></thead><tbody><tr><td>2.4</td><td> </td></tr></tbody></table>"#;
        let json = html_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        match &rows[0] {
            JsonVal::Obj(m) => match m.get("note") {
                Some(JsonVal::Null) => {}
                other => panic!("empty cell is not Null: {other:?}"),
            },
            _ => panic!("not an object"),
        }
        assert_eq!(jnum(&rows[0], "note"), None);
    }

    #[test]
    fn html_headerless_table_is_none() {
        let body = r#"<table><tbody><tr><td>1.2</td><td>2.3</td></tr></tbody></table>"#;
        assert!(html_to_json(body).is_none());
    }

    #[test]
    fn html_table_after_a_headerless_one_reads() {
        let body = r#"<table><tbody><tr><td>1.2</td><td>2.3</td></tr></tbody></table>
<table><thead><tr><th>Mag</th></tr></thead><tbody><tr><td>3.5</td></tr></tbody></table>"#;
        let json = html_to_json(body).unwrap();
        let rows = match &json {
            JsonVal::Arr(a) => a,
            _ => panic!("not an array"),
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jnum(&rows[0], "mag"), Some(3.5));
    }
}

#[cfg(test)]
mod fixed_width_series_tests {
    use super::*;

    fn pds3_column(name: &str) -> pds3_table::TableColumn {
        pds3_table::TableColumn {
            name: name.to_string(),
            unit: None,
            data_type: Some("ASCII_REAL".to_string()),
            missing_constant: None,
            sampling_name: String::new(),
            sampling_unit: String::new(),
            sampling_min: None,
            sampling_max: None,
            start_byte: 0,
            bytes: 0,
        }
    }

    fn pds4_column(name: &str) -> pds4::Pds4Column {
        pds4::Pds4Column {
            name: name.to_string(),
            unit: None,
            data_type: Some("ASCII_REAL".to_string()),
            missing_constant: None,
            sampling_name: String::new(),
            sampling_unit: String::new(),
            sampling_min: None,
            sampling_max: None,
            start_byte: None,
            bytes: None,
        }
    }

    fn pds4_binary_column(name: &str) -> pds4_binary::Pds4BinaryColumn {
        pds4_binary::Pds4BinaryColumn {
            name: name.to_string(),
            unit: None,
            data_type: Some("IEEE754LSBDouble".to_string()),
            missing_constant: None,
            sampling_name: String::new(),
            sampling_unit: String::new(),
            sampling_min: None,
            sampling_max: None,
            start_byte: None,
            bytes: None,
        }
    }

    #[test]
    fn pds3_fixed_width_series_reads_axis_and_columns() {
        let table = pds3_table::Pds3Table {
            columns: vec![
                pds3_column("TIME_OFFSET"),
                pds3_column("RADIOMETER1"),
                pds3_column("PHOTOMETER1"),
            ],
            rows: vec![
                pds3_table::TableRow {
                    values: vec![Some(10.0), Some(1.5), None],
                },
                pds3_table::TableRow {
                    values: vec![Some(20.0), Some(2.5), Some(3.5)],
                },
            ],
        };
        let bin = pds3_table::pack(&table);
        let series = series_parse_bin("pds3_fixed_width", &bin).expect("series parses");
        assert_eq!(series, vec![(10.0, 1.5, 1), (20.0, 2.5, 1), (20.0, 3.5, 2)]);
    }

    #[test]
    fn pds4_fixed_width_series_reads_axis_and_columns() {
        let table = pds4::Pds4Table {
            columns: vec![pds4_column("TIME"), pds4_column("RADIANCE")],
            rows: vec![
                pds4::Pds4Row {
                    values: vec![Some(1.0), Some(9.0)],
                },
                pds4::Pds4Row {
                    values: vec![Some(2.0), Some(8.0)],
                },
            ],
            delimited: false,
            delimiter: None,
        };
        let bin = pds4::pack(&table);
        let series = series_parse_bin("pds4_fixed_width", &bin).expect("series parses");
        assert_eq!(series, vec![(1.0, 9.0, 1), (2.0, 8.0, 1)]);
    }

    #[test]
    fn fixed_width_series_rejects_foreign_bytes() {
        assert!(series_parse_bin("pds3_fixed_width", b"XXXX").is_none());
        assert!(series_parse_bin("pds4_fixed_width", b"XXXX").is_none());
        assert!(series_parse_bin("pds4_binary", b"XXXX").is_none());
    }

    #[test]
    fn hapi_csv_series_parses_written_tsv_and_rejects_foreign_bytes() {
        let text = hapi_csv::write_tsv(&[(1.0, 5.0, 1), (2.0, 6.0, 2)]).unwrap();
        let series = series_parse_bin("hapi_csv", text.as_bytes()).expect("series parses");
        assert_eq!(series, vec![(1.0, 5.0, 1), (2.0, 6.0, 2)]);
        assert!(series_parse_bin("hapi_csv", b"XXXX").is_none());
    }

    #[test]
    fn omni2_daily_series_carries_its_own_names_not_the_hourly_ones() {
        let text = omni2::write_tsv(&[(1.0, -3.2, omni2::COMP_BZ), (2.0, 4.1, omni2::COMP_BY)])
            .expect("TSV writes");
        let series =
            series_parse_bin("omni2_serie_daily", text.as_bytes()).expect("daily series parses");
        assert_eq!(
            series,
            vec![(1.0, -3.2, omni2::COMP_BZ), (2.0, 4.1, omni2::COMP_BY)]
        );
        assert_eq!(
            series_component_name("omni2_serie_daily", omni2::COMP_BZ),
            Some("omni_imf_bz_gsm_nt_daily")
        );
        assert_eq!(
            series_component_name("omni2_serie", omni2::COMP_BZ),
            Some("omni_imf_bz_gsm_nt")
        );
        assert_ne!(
            series_component_name("omni2_serie_daily", omni2::COMP_BZ),
            series_component_name("omni2_serie", omni2::COMP_BZ)
        );
        assert!(series_parse_bin("omni2_serie_daily", b"XXXX").is_none());
    }

    #[test]
    fn pds3_named_series_carries_column_names_verbatim() {
        let table = pds3_table::Pds3Table {
            columns: vec![
                pds3_column("TIME_OFFSET"),
                pds3_column("RADIOMETER1"),
                pds3_column("PHOTOMETER1"),
            ],
            rows: vec![pds3_table::TableRow {
                values: vec![Some(10.0), Some(1.5), None],
            }],
        };
        let bin = pds3_table::pack(&table);
        let named = series_named("pds3_fixed_width", &bin).expect("named series parses");
        assert_eq!(
            named.names,
            vec!["TIME_OFFSET", "RADIOMETER1", "PHOTOMETER1"]
        );
        assert_eq!(named.rows.len(), 1);
        let row = named.rows[0];
        assert_eq!(row.comp, 1);
        assert_eq!(
            named.names.get(row.comp as usize),
            Some(&"RADIOMETER1".to_string())
        );
    }

    #[test]
    fn pds4_named_series_excludes_axis_and_maps_comp_to_name() {
        let table = pds4::Pds4Table {
            columns: vec![pds4_column("TIME"), pds4_column("RADIANCE")],
            rows: vec![pds4::Pds4Row {
                values: vec![Some(2.0), Some(8.0)],
            }],
            delimited: false,
            delimiter: None,
        };
        let bin = pds4::pack(&table);
        let named = series_named("pds4_fixed_width", &bin).expect("named series parses");
        assert_eq!(named.names, vec!["TIME", "RADIANCE"]);
        assert_eq!(named.rows.len(), 1);
        let row = named.rows[0];
        assert_eq!(row.t, 2.0);
        assert_eq!(row.comp, 1);
        assert_eq!(
            named.names.get(row.comp as usize),
            Some(&"RADIANCE".to_string())
        );
    }

    #[test]
    fn pds4_binary_series_reads_axis_and_columns() {
        let table = pds4_binary::Pds4BinaryTable {
            columns: vec![pds4_binary_column("TIME"), pds4_binary_column("DOPPLER")],
            rows: vec![
                pds4_binary::Pds4BinaryRow {
                    values: vec![Some(1.0), Some(9.0)],
                },
                pds4_binary::Pds4BinaryRow {
                    values: vec![Some(2.0), Some(8.0)],
                },
            ],
        };
        let bin = pds4_binary::write_table(&table).into_bytes();
        let series = series_parse_bin("pds4_binary", &bin).expect("series parses");
        assert_eq!(series, vec![(1.0, 9.0, 1), (2.0, 8.0, 1)]);
    }

    #[test]
    fn pds4_binary_named_series_excludes_axis_and_maps_comp_to_name() {
        let table = pds4_binary::Pds4BinaryTable {
            columns: vec![pds4_binary_column("TIME"), pds4_binary_column("DOPPLER")],
            rows: vec![pds4_binary::Pds4BinaryRow {
                values: vec![Some(2.0), Some(8.0)],
            }],
        };
        let bin = pds4_binary::write_table(&table).into_bytes();
        let named = series_named("pds4_binary", &bin).expect("named series parses");
        assert_eq!(named.names, vec!["TIME", "DOPPLER"]);
        assert_eq!(named.rows.len(), 1);
        let row = named.rows[0];
        assert_eq!(row.t, 2.0);
        assert_eq!(row.comp, 1);
        assert_eq!(
            named.names.get(row.comp as usize),
            Some(&"DOPPLER".to_string())
        );
    }

    fn pad_card(kw: &str, value: &str) -> [u8; 80] {
        let mut card = [b' '; 80];
        let k = kw.as_bytes();
        card[..k.len().min(8)].copy_from_slice(&k[..k.len().min(8)]);
        card[8] = b'=';
        let v = value.as_bytes();
        card[10..10 + v.len().min(20)].copy_from_slice(&v[..v.len().min(20)]);
        card
    }

    fn fits_image(cards: &[(&str, &str)], raw: &[u8]) -> Vec<u8> {
        let mut buf: Vec<u8> = Vec::new();
        let mut header: Vec<u8> = Vec::new();
        header.extend_from_slice(&pad_card("SIMPLE", "T"));
        for (k, v) in cards {
            header.extend_from_slice(&pad_card(k, v));
        }
        header.extend_from_slice(&pad_card("END", ""));
        while !header.len().is_multiple_of(2880) {
            header.extend_from_slice(&[b' '; 80]);
        }
        buf.extend_from_slice(&header);
        buf.extend_from_slice(raw);
        while !buf.len().is_multiple_of(2880) {
            buf.push(0);
        }
        buf
    }

    #[test]
    fn pds4_fits_series_reads_band_mean() {
        let mut raw = Vec::new();
        for v in [1.0f32, 2.0, 3.0, 4.0] {
            raw.extend_from_slice(&v.to_be_bytes());
        }
        let buf = fits_image(
            &[
                ("BITPIX", "-32"),
                ("NAXIS", "2"),
                ("NAXIS1", "2"),
                ("NAXIS2", "2"),
                ("BUNIT", "'K'"),
            ],
            &raw,
        );
        let series = series_parse_bin("pds4_fits", &buf).expect("series parses");
        assert_eq!(series, vec![(0.0, 2.5, 0)]);
    }

    #[test]
    fn pds4_fits_named_series_carries_bunit_name() {
        let mut raw = Vec::new();
        for v in [1.0f32, 2.0, 3.0, 4.0] {
            raw.extend_from_slice(&v.to_be_bytes());
        }
        let buf = fits_image(
            &[
                ("BITPIX", "-32"),
                ("NAXIS", "2"),
                ("NAXIS1", "2"),
                ("NAXIS2", "2"),
                ("BUNIT", "'K'"),
            ],
            &raw,
        );
        let named = series_named("pds4_fits", &buf).expect("named series parses");
        assert_eq!(named.names, vec!["K"]);
        assert_eq!(named.rows.len(), 1);
        assert_eq!(named.rows[0].comp, 0);
        assert_eq!(named.rows[0].value, 2.5);
    }

    #[test]
    fn gras_2c_series_reads_records() {
        let bin = gras_2c::write_table(&[(1.5e9, 2.5, 0), (1.5e9 + 1.0, -3.5, 1)]).into_bytes();
        let series = series_parse_bin("gras_2c", &bin).expect("series parses");
        assert_eq!(series, vec![(1.5e9, 2.5, 0), (1.5e9 + 1.0, -3.5, 1)]);
    }

    #[test]
    fn gras_2c_named_series_carries_gate_channels_without_a_band() {
        let bin = gras_2c::write_table(&[(1.5e9, 2.5, 0), (1.5e9 + 1.0, -3.5, 3)]).into_bytes();
        let named = series_named("gras_2c", &bin).expect("named series parses");
        assert_eq!(
            named.names,
            vec![
                "gras_2c_gate_0000",
                "gras_2c_gate_0001",
                "gras_2c_gate_0002",
                "gras_2c_gate_0003",
            ]
        );
        assert_eq!(named.rows.len(), 2);
        assert_eq!(named.rows[1].comp, 3);
        assert_eq!(named.rows[0].value, 2.5);
        assert_eq!(named.rows[0].freq, spectral::SPECTRAL_NO_BAND);
        assert_eq!(named.rows[0].bin_width, spectral::SPECTRAL_NO_BAND);
    }

    #[test]
    fn gras_2c_declares_gate_channels_without_field_lines() {
        let bin = gras_2c::write_table(&[(1.5e9, 2.5, 0), (1.5e9 + 1.0, -3.5, 3)]).into_bytes();
        let named = series_named("gras_2c", &bin).expect("named series parses");
        let fields = series_declared_fields("gras_2c", &named.names, 604800.0);
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[0].name, "gras_2c_gate_0000");
        assert_eq!(fields[3].name, "gras_2c_gate_0003");
        assert_eq!(fields[0].unit, gras_2c::GATE_UNIT);
        assert_eq!(fields[0].tau, 604800.0);
        assert_eq!(fields[0].freq, spectral::SPECTRAL_NO_BAND);
        assert_eq!(fields[0].bin_width, spectral::SPECTRAL_NO_BAND);
        let joined: Vec<&str> = named
            .rows
            .iter()
            .filter_map(|row| {
                let name = series_component_name("gras_2c", row.comp)
                    .or_else(|| named.names.get(row.comp as usize).map(String::as_str))?;
                fields
                    .iter()
                    .find(|fc| fc.name == name)
                    .map(|fc| fc.name.as_str())
            })
            .collect();
        assert_eq!(joined.len(), named.rows.len());
        assert_eq!(joined, vec!["gras_2c_gate_0000", "gras_2c_gate_0003"]);
    }

    #[test]
    fn acs_nir_named_series_carries_raw_bins_without_field_lines() {
        let raw = include_bytes!("pds4_fixtures/exomars_acs_nir_ec_first1.tab");
        let named = series_named("pds4_acs_nir", raw).expect("named series parses");
        assert_eq!(named.names.len(), acs_nir::ROW_DATA_COUNT);
        assert_eq!(named.names[0], "acs_nir_bin_0000");
        assert_eq!(named.names[639], "acs_nir_bin_0639");
        assert_eq!(named.names[1279], "acs_nir_bin_1279");
        assert_eq!(named.rows.len(), acs_nir::ROW_DATA_COUNT);
        assert_eq!(named.rows[0].comp, 0);
        assert_eq!(named.rows[1279].comp, 1279);
        assert_eq!(named.rows[0].freq, spectral::SPECTRAL_NO_BAND);
        assert_eq!(named.rows[0].bin_width, spectral::SPECTRAL_NO_BAND);
        let fields = series_declared_fields("pds4_acs_nir", &named.names, 604800.0);
        assert_eq!(fields.len(), acs_nir::ROW_DATA_COUNT);
        assert_eq!(fields[0].name, "acs_nir_bin_0000");
        assert_eq!(fields[0].unit, acs_nir::UNIT);
        assert_eq!(fields[0].tau, acs_nir::TAU_INTEGRATION_S);
        let joined: Vec<&str> = named
            .rows
            .iter()
            .filter_map(|row| {
                let name = series_component_name("pds4_acs_nir", row.comp)
                    .or_else(|| named.names.get(row.comp as usize).map(String::as_str))?;
                fields
                    .iter()
                    .find(|fc| fc.name == name)
                    .map(|fc| fc.name.as_str())
            })
            .collect();
        assert_eq!(joined.len(), named.rows.len());
    }

    #[test]
    fn named_series_is_none_for_foreign_formats() {
        assert!(series_named("drs_fits", b"XXXX").is_none());
        assert!(series_parse_bin("drs_fits", b"XXXX").is_none());
        assert!(series_named("pds3_fixed_width", b"XXXX").is_none());
        assert!(series_named("pds4_binary", b"XXXX").is_none());
        assert!(series_named("pds4_fits", b"XXXX").is_none());
        assert!(series_named("gras_2c", b"XXXX").is_none());
        assert!(series_named("pds4_acs_nir", b"XXXX").is_none());
    }

    #[test]
    fn astrometry_series_reads_a_direction_series_without_a_scalar_slot() {
        let series = astrometry_series::AstroSeries {
            name: "uranu".to_string(),
            samples: vec![
                astrometry_series::AstroSample {
                    tdb: 2.4e9,
                    ra_deg: 288.7273,
                    dec_deg: -22.7528,
                    e_ra_mas: 57.0,
                    e_dec_mas: 49.0,
                },
                astrometry_series::AstroSample {
                    tdb: 2.4e9 + 86400.0,
                    ra_deg: 288.7291,
                    dec_deg: -22.7521,
                    e_ra_mas: 47.0,
                    e_dec_mas: 42.0,
                },
            ],
        };
        let bin = astrometry_series::write_bin(std::slice::from_ref(&series))
            .expect("finite measured samples write");
        assert_eq!(astrometry_series_counts(&bin), Some((1, 2)));
        assert_eq!(verify_records("astrometry_series", &bin), Some(2));
        assert!(series_named("astrometry_series", &bin).is_none());
        assert!(astrometry_series_counts(b"XXXX").is_none());
        assert!(verify_records("astrometry_series", b"XXXX").is_none());
    }

    #[test]
    fn nsdb_reads_a_position_direction_series() {
        let mut bin = Vec::new();
        bin.extend_from_slice(&nsdb::MAGIC);
        bin.extend_from_slice(&1u32.to_le_bytes());
        bin.extend_from_slice(&1.02e9f64.to_le_bytes());
        bin.extend_from_slice(&311.4545f64.to_le_bytes());
        bin.extend_from_slice(&(-18.1667f64).to_le_bytes());
        bin.extend_from_slice(&0.0f64.to_le_bytes());
        bin.extend_from_slice(&807u32.to_le_bytes());
        bin.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(verify_records("nsdb", &bin), Some(1));
        let obs = nsdb::parse_bin(&bin).expect("the record parses");
        let d = nsdb::direction_unit(obs[0].ra_deg, obs[0].dec_deg).expect("a direction");
        assert!((d[0] * d[0] + d[1] * d[1] + d[2] * d[2] - 1.0).abs() < 1e-12);
        assert!(verify_records("nsdb", b"XXXX").is_none());
    }

    #[test]
    fn tar_zst_manifests_count_members_without_the_archive() {
        let members = vec![
            tar_zst::Member {
                name: "lp_dataset_patched/".into(),
                size: 0,
                offset: 512,
                mtime: 0,
                order: 0,
                kind: b'5',
            },
            tar_zst::Member {
                name: "lp_dataset_patched/06/ph012_lc2_172.npy".into(),
                size: 131_200,
                offset: 1024,
                mtime: 0,
                order: 1,
                kind: b'0',
            },
        ];
        let bin = tar_zst::encode(&members).expect("the manifest encodes");
        assert_eq!(verify_records("tar_zst", &bin), Some(2));
        assert!(verify_records("tar_zst", b"TZM1").is_none());
        assert!(verify_records("tar_zst", b"ZIPT\x01\x00\x00\x00").is_none());
    }
}

#[cfg(test)]
mod edf_arm_tests {
    use super::*;

    struct Sig {
        label: &'static str,
        unit: &'static str,
        p_min: f64,
        p_max: f64,
        d_min: f64,
        d_max: f64,
        digital: Vec<i16>,
    }

    fn put(v: &mut Vec<u8>, s: &str, len: usize) {
        let mut f = s.as_bytes().to_vec();
        f.resize(len, b' ');
        v.extend_from_slice(&f);
    }

    fn synth(sigs: &[Sig]) -> Vec<u8> {
        let ns = sigs.len();
        let mut h = Vec::new();
        put(&mut h, "0", 8);
        put(&mut h, "patient", 80);
        put(&mut h, "recording", 80);
        put(&mut h, "01.01.20", 8);
        put(&mut h, "00.00.00", 8);
        put(&mut h, &(256 + 256 * ns).to_string(), 8);
        put(&mut h, "EDF+C", 44);
        put(&mut h, "1", 8);
        put(&mut h, "1", 8);
        put(&mut h, &ns.to_string(), 4);
        for s in sigs {
            put(&mut h, s.label, 16);
        }
        for _ in sigs {
            put(&mut h, "", 80);
        }
        for s in sigs {
            put(&mut h, s.unit, 8);
        }
        for s in sigs {
            put(&mut h, &s.p_min.to_string(), 8);
        }
        for s in sigs {
            put(&mut h, &s.p_max.to_string(), 8);
        }
        for s in sigs {
            put(&mut h, &s.d_min.to_string(), 8);
        }
        for s in sigs {
            put(&mut h, &s.d_max.to_string(), 8);
        }
        for _ in sigs {
            put(&mut h, "", 80);
        }
        for s in sigs {
            put(&mut h, &s.digital.len().to_string(), 8);
        }
        for _ in sigs {
            put(&mut h, "", 32);
        }
        for s in sigs {
            for v in &s.digital {
                h.extend_from_slice(&v.to_le_bytes());
            }
        }
        h
    }

    #[test]
    fn edf_arm_emits_voltage_channels_at_the_anchor() {
        let bytes = synth(&[Sig {
            label: "EEG Fpz-Cz",
            unit: "uV",
            p_min: 0.0,
            p_max: 100.0,
            d_min: 0.0,
            d_max: 100.0,
            digital: vec![0, 50, 100],
        }]);
        let position = Position::Barycenter {
            body_name: "receiver-a".to_string(),
            scale: 1.0,
        };
        let channels = edf_emit_channels(&bytes, &position, 100.0, 60.0);
        assert_eq!(channels.len(), 3);
        let (ch, fc) = &channels[2];
        assert_eq!(fc.unit, "V");
        assert_eq!(ch.station_code.as_deref(), Some("EEG Fpz-Cz"));
        assert_eq!(ch.z, 0.0);
        assert_eq!(ch.freq, 0.0);
        assert_eq!(ch.bin_width, 0.0);
        assert_eq!(ch.epoch, 100.0);
        assert!((ch.value - 1.0e-4).abs() < 1.0e-12);
        match &ch.position {
            Position::Barycenter { body_name, scale } => {
                assert_eq!(body_name, "receiver-a");
                assert_eq!(*scale, 1.0);
            }
            _ => panic!("anchor is not the source frame"),
        }
    }

    #[test]
    fn edf_arm_skips_a_unit_with_no_honest_force() {
        let bytes = synth(&[
            Sig {
                label: "EEG",
                unit: "uV",
                p_min: 0.0,
                p_max: 100.0,
                d_min: 0.0,
                d_max: 100.0,
                digital: vec![0, 50, 100],
            },
            Sig {
                label: "SpO2",
                unit: "%",
                p_min: 0.0,
                p_max: 100.0,
                d_min: 0.0,
                d_max: 100.0,
                digital: vec![97, 98],
            },
        ]);
        let channels = edf_emit_channels(&bytes, &Position::Source, 1.0, 1.0);
        assert_eq!(channels.len(), 3);
        assert!(
            channels
                .iter()
                .all(|(c, _)| c.station_code.as_deref() != Some("SpO2"))
        );
    }

    #[test]
    fn edf_arm_skips_samples_whose_physical_value_is_absent() {
        let bytes = synth(&[Sig {
            label: "overflow",
            unit: "V",
            p_min: -1.7e308,
            p_max: 1.7e308,
            d_min: 0.0,
            d_max: 0.0,
            digital: vec![100],
        }]);
        let channels = edf_emit_channels(&bytes, &Position::Source, 1.0, 1.0);
        assert!(channels.is_empty());
    }

    #[test]
    fn edf_arm_emits_every_sample_per_signal() {
        let bytes = synth(&[Sig {
            label: "EEG",
            unit: "V",
            p_min: 0.0,
            p_max: 20.0,
            d_min: 0.0,
            d_max: 20.0,
            digital: (0..20).collect(),
        }]);
        let channels = edf_emit_channels(&bytes, &Position::Source, 1.0, 1.0);
        assert_eq!(channels.len(), 20);
    }
}

#[cfg(test)]
mod alerce_ztf_tests {
    use super::*;

    fn field(name: &str) -> FieldConfig {
        FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau: 3600.0,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: "mag".to_string(),
            freq: 0.0,
            bin_width: 0.0,
            fold: None,
            aperture: Aperture::None,
        }
    }

    #[test]
    fn detections_place_both_magnitudes_at_the_mjd_and_ra_dec() {
        let table = alerce_ztf::Table {
            names: alerce_ztf::COLUMN_NAMES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            rows: vec![
                vec![
                    Some(335.0084159),
                    Some(-2.8403368),
                    Some(59134.1708681),
                    Some(20.4959),
                    Some(20.4162),
                ],
                vec![
                    Some(335.0083128),
                    Some(-2.84042),
                    Some(59134.2279398),
                    Some(19.68048),
                    None,
                ],
            ],
        };
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let channels = alerce_ztf_channels(
            &table,
            &[
                field("alerce_ztf_detection_magpsf"),
                field("alerce_ztf_detection_magap"),
            ],
            &lsk,
        );
        assert_eq!(channels.len(), 3);
        assert_eq!(channels[0].0.value, 20.4959);
        assert_eq!(channels[0].0.name, "alerce_ztf_detection_magpsf");
        assert_eq!(channels[1].0.value, 20.4162);
        assert_eq!(channels[1].0.name, "alerce_ztf_detection_magap");
        assert_eq!(channels[2].0.value, 19.68048);
        let t0 = alerce_ztf::mjd_to_tdb(59134.1708681, &lsk).unwrap();
        let t1 = alerce_ztf::mjd_to_tdb(59134.2279398, &lsk).unwrap();
        assert_eq!(channels[0].0.epoch, t0);
        assert_eq!(channels[1].0.epoch, t0);
        assert_eq!(channels[2].0.epoch, t1);
        match &channels[0].0.position {
            Position::StateVector { p, .. } => {
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                assert!((r - 1.0).abs() < 1e-12);
            }
            other => panic!("expected a state vector from RA/Dec, read {other:?}"),
        }
    }

    #[test]
    fn an_absent_magnitude_stays_absent() {
        let table = alerce_ztf::Table {
            names: alerce_ztf::COLUMN_NAMES
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            rows: vec![vec![
                Some(335.0084159),
                Some(-2.8403368),
                Some(59134.1708681),
                None,
                None,
            ]],
        };
        let lsk = crate::archivar::embedded_lsk().unwrap();
        let channels = alerce_ztf_channels(
            &table,
            &[
                field("alerce_ztf_detection_magpsf"),
                field("alerce_ztf_detection_magap"),
            ],
            &lsk,
        );
        assert!(channels.is_empty());
    }
}

#[cfg(test)]
mod blinkverse_frb_tests {
    use super::*;

    fn field(name: &str) -> FieldConfig {
        FieldConfig {
            key: name.to_string(),
            name: name.to_string(),
            band_id: None,
            tau: 604800.0,
            tau_src: crate::archivar::types::TauSource::Measured,
            unit: "deg".to_string(),
            freq: 0.0,
            bin_width: 0.0,
            fold: None,
            aperture: Aperture::None,
        }
    }

    fn table() -> blinkverse::Table {
        blinkverse::Table {
            names: vec!["DM".to_string(), "RA".to_string(), "Dec".to_string()],
            rows: vec![
                vec![Some(460.8), Some(334.375), Some(-72.192722222222)],
                vec![Some(200.0), Some(15.0), None],
                vec![None, Some(15.0), Some(10.0)],
            ],
        }
    }

    #[test]
    fn dispatch_roundtrips_named_columns_and_places_ra_dec() {
        let parsed =
            blinkverse::parse_bin(&blinkverse::write_bin(&table())).expect("roundtrip parses");
        let channels = blinkverse_frb_channels(&parsed, &[field("DM")], 1234.0);
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].0.value, 460.8);
        assert_eq!(channels[0].0.epoch, 1234.0);
        assert_eq!(channels[0].0.name, "DM");
        match &channels[0].0.position {
            Position::StateVector { p, .. } => {
                let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                assert!((r - 1.0).abs() < 1e-12);
            }
            other => panic!("expected a state vector from RA/Dec, read {other:?}"),
        }
    }

    #[test]
    fn absent_cell_stays_absent_and_a_missing_dec_is_not_fabricated() {
        let parsed =
            blinkverse::parse_bin(&blinkverse::write_bin(&table())).expect("roundtrip parses");
        let channels = blinkverse_frb_channels(&parsed, &[field("DM")], 0.0);
        assert_eq!(channels.len(), 2);
        assert!(matches!(channels[1].0.position, Position::Source));
        assert!(channels.iter().all(|(c, _)| c.value.is_finite()));
    }
}

#[cfg(test)]
mod tar_fits_tests {
    use super::*;

    fn card(kw: &str, value: &str) -> [u8; 80] {
        let mut card = [b' '; 80];
        let k = kw.as_bytes();
        card[..k.len().min(8)].copy_from_slice(&k[..k.len().min(8)]);
        card[8] = b'=';
        let v = value.as_bytes();
        let n = v.len().min(60);
        card[10..10 + n].copy_from_slice(&v[..n]);
        card
    }

    fn fits_image() -> Vec<u8> {
        let mut buf: Vec<u8> = Vec::new();
        let mut header: Vec<u8> = Vec::new();
        header.extend_from_slice(&card("SIMPLE", "T"));
        header.extend_from_slice(&card("BITPIX", "-32"));
        header.extend_from_slice(&card("NAXIS", "2"));
        header.extend_from_slice(&card("NAXIS1", "2"));
        header.extend_from_slice(&card("NAXIS2", "2"));
        header.extend_from_slice(&card("BUNIT", "'K'"));
        header.extend_from_slice(&card("END", ""));
        while !header.len().is_multiple_of(2880) {
            header.extend_from_slice(&[b' '; 80]);
        }
        buf.extend_from_slice(&header);
        for v in [1.0f32, 2.0, 3.0, 4.0] {
            buf.extend_from_slice(&v.to_be_bytes());
        }
        while !buf.len().is_multiple_of(2880) {
            buf.push(0);
        }
        buf
    }

    fn tar_header(name: &str, size: usize) -> [u8; 512] {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        let octal = format!("{size:011o}");
        h[124..135].copy_from_slice(octal.as_bytes());
        h[156] = b'0';
        h[257..262].copy_from_slice(b"ustar");
        h[148..156].fill(b' ');
        let sum: u32 = h.iter().map(|&b| b as u32).sum();
        let checksum = format!("{sum:06o}");
        h[148..154].copy_from_slice(checksum.as_bytes());
        h[154] = 0;
        h[155] = b' ';
        h
    }

    fn tar_of(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut tar = Vec::new();
        for (name, data) in members {
            tar.extend_from_slice(&tar_header(name, data.len()));
            tar.extend_from_slice(data);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        }
        tar.extend_from_slice(&[0u8; 1024]);
        tar
    }

    #[test]
    fn fits_to_json_summarises_an_image_only_fits() {
        let img = fits_image();
        let json = fits_to_json(&img).expect("an image-only FITS yields band rows");
        let JsonVal::Arr(rows) = &json else {
            panic!("fits_to_json yields an array of band rows")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jnum(&rows[0], "mean"), Some(2.5));
        assert_eq!(jnum(&rows[0], "npix"), Some(4.0));
        assert_eq!(jstr(&rows[0], "band").as_deref(), Some("K"));
    }

    #[test]
    fn tar_fits_ingests_a_plain_tar_image_member() {
        let tar = tar_of(&[("JADES-GS-z13-0-F444W.fits", fits_image())]);
        let json = tar_fits_bytes_to_json(&tar, &[]).expect("the tar ingests");
        let JsonVal::Obj(map) = &json else {
            panic!("the tar yields an object keyed by member")
        };
        let member = map.get("JADES-GS-z13-0-F444W").expect("the member key");
        let JsonVal::Arr(rows) = member else {
            panic!("the member yields band rows")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jnum(&rows[0], "mean"), Some(2.5));
        assert_eq!(jnum(&rows[0], "npix"), Some(4.0));
        assert_eq!(jstr(&rows[0], "band").as_deref(), Some("K"));
    }

    #[test]
    fn tar_fits_skips_a_member_that_carries_no_fits() {
        let tar = tar_of(&[("readme.txt", b"abc".to_vec())]);
        assert!(tar_fits_bytes_to_json(&tar, &[]).is_none());
    }

    #[test]
    fn tar_fits_honors_the_wanted_member_filter() {
        let tar = tar_of(&[("F444W.fits", fits_image())]);
        assert!(tar_fits_bytes_to_json(&tar, &["F444W".to_string()]).is_some());
        assert!(tar_fits_bytes_to_json(&tar, &["F090W".to_string()]).is_none());
    }

    #[test]
    fn tar_fits_keys_members_of_distinct_directories_distinctly() {
        let tar = tar_of(&[
            ("JADES-GS-z13-0/data_f090w.fits", fits_image()),
            ("JADES-GS-z13-0/data_f444w.fits", fits_image()),
            ("JADES-GS-z10-0/data_f090w.fits", fits_image()),
        ]);
        let json = tar_fits_bytes_to_json(&tar, &[]).expect("the tar ingests");
        let JsonVal::Obj(map) = &json else {
            panic!("the tar yields an object keyed by member")
        };
        assert_eq!(map.len(), 3, "each member keeps its own directory");
        assert!(map.contains_key("JADES-GS-z13-0/data_f090w"));
        assert!(map.contains_key("JADES-GS-z13-0/data_f444w"));
        assert!(map.contains_key("JADES-GS-z10-0/data_f090w"));
    }

    #[test]
    fn camera_angles_frames_become_json_rows() {
        let text = "\
  0.2442136377841061D+07    00000050                            JULIAN_DATE&FDS
  0.1074370232710200D+05 -0.2377632467018400D+04  0.1995419166206000D+04 SXSYSZ
  0.1602669234243153D+03 -0.6646872148909559D+01  0.3298682679340727D+03 C1C2C3
";
        let json = camera_angles_frames_to_json(text).expect("the frames yield rows");
        let JsonVal::Arr(rows) = &json else {
            panic!("camera angles yield an array of frames")
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(jstr(&rows[0], "fds").as_deref(), Some("00000050"));
        assert_eq!(jnum(&rows[0], "sx"), Some(10743.702327102));
    }

    #[test]
    fn camera_angles_yield_no_rows_without_a_frame() {
        assert!(camera_angles_frames_to_json("not a camera-angle file").is_none());
    }
}

#[cfg(test)]
mod themis_asi_bin_tests {
    use super::*;

    const TKDG_ROWS: usize = 256;

    fn tkdg(frames: &[(f64, Vec<u16>)]) -> Vec<u8> {
        let mut out = String::new();
        for (epoch, rows) in frames {
            assert_eq!(rows.len(), TKDG_ROWS);
            out.push_str(&format!("{epoch}"));
            for value in rows {
                out.push_str(&format!(",{value}"));
            }
            out.push('\n');
        }
        out.into_bytes()
    }

    fn fodg(frames: &[(f64, Vec<f32>)], az_bins: u32, el_bins: u32) -> Vec<u8> {
        themis_asi::write_fodg_tsv(az_bins as usize, el_bins as usize, frames)
            .unwrap_or_default()
            .into_bytes()
    }

    #[test]
    fn timed_keogram_reaches_samples_and_declared_fields() {
        let epoch = 1_765_000_000.0;
        let mut rows = vec![0u16; TKDG_ROWS];
        rows[3] = 42;
        rows[255] = 900;
        let bytes = tkdg(&[(epoch, rows)]);
        let rows = series_parse_bin("themis_asi_timed_keogram", &bytes).expect("tkdg parses");
        assert_eq!(rows.len(), TKDG_ROWS);
        assert_eq!(rows[3], (epoch, 42.0, 3));
        assert_eq!(rows[255], (epoch, 900.0, 255));

        let named = series_named("themis_asi_timed_keogram", &bytes).expect("named series");
        assert_eq!(named.names.len(), TKDG_ROWS);
        assert_eq!(
            named.names[3],
            "themis_asi_timed_keogram_row_0003".to_string()
        );
        let fields = series_declared_fields("themis_asi_timed_keogram", &named.names, 60.0);
        assert_eq!(fields.len(), TKDG_ROWS);
        assert_eq!(fields[3].key, "themis_asi_timed_keogram_row_0003");
        assert_eq!(fields[3].unit, themis_asi::UNIT);
        assert_eq!(fields[3].tau, 60.0);
        assert_eq!(fields[3].aperture, Aperture::None);
        assert_eq!(fields[3].freq, spectral::SPECTRAL_NO_BAND);
    }

    #[test]
    fn full_frame_cube_reaches_samples_without_nan_cells() {
        let epoch = 1_765_000_060.0;
        let bytes = fodg(&[(epoch, vec![1.0, f32::NAN, 3.0, 4.0, 5.0, 6.0])], 3, 2);
        let rows = series_parse_bin("themis_asi_fodg", &bytes).expect("fodg parses");
        assert_eq!(
            rows,
            vec![
                (epoch, 1.0, 0),
                (epoch, 3.0, 2),
                (epoch, 4.0, 3),
                (epoch, 5.0, 4),
                (epoch, 6.0, 5),
            ]
        );

        let named = series_named("themis_asi_fodg", &bytes).expect("named series");
        assert_eq!(named.names.len(), 6);
        assert_eq!(named.names[2], "themis_asi_fodg_cell_0002".to_string());
        assert_eq!(named.rows.len(), 5);
        let fields = series_declared_fields("themis_asi_fodg", &named.names, 60.0);
        assert_eq!(fields.len(), 6);
        assert_eq!(fields[2].key, "themis_asi_fodg_cell_0002");
        assert_eq!(fields[2].unit, themis_asi::UNIT);
        assert_eq!(fields[2].aperture, Aperture::None);
    }

    #[test]
    fn foreign_truncated_and_empty_grid_bins_stay_void() {
        assert!(series_parse_bin("themis_asi_timed_keogram", b"XXXX").is_none());
        assert!(series_parse_bin("themis_asi_fodg", b"XXXX").is_none());
        let ok = tkdg(&[(1.0, vec![0u16; TKDG_ROWS])]);
        assert!(series_parse_bin("themis_asi_timed_keogram", &ok[..ok.len() - 1]).is_none());
        assert!(themis_asi::write_fodg_tsv(0, 2, &[]).is_none());
    }
}

pub fn series_field_name<'a>(format: &str, comp: u32, names: &'a [String]) -> Option<&'a str> {
    series_component_name(format, comp).or_else(|| names.get(comp as usize).map(String::as_str))
}

pub fn field_line_matches(fc: &FieldConfig, name: &str) -> bool {
    fc.name == name || fc.key == name
}

pub fn ambiguous_field_names(sources: &[SourceConfig]) -> HashSet<(String, Option<String>)> {
    let mut keys: HashMap<(String, Option<String>), HashSet<String>> = HashMap::new();
    for src in sources {
        for e in &src.extracts {
            if let Extract::Field(fc) = e {
                keys.entry((fc.name.clone(), src.station_code.clone()))
                    .or_default()
                    .insert(fc.key.clone());
            }
        }
    }
    keys.into_iter()
        .filter_map(|(name, keys)| (keys.len() > 1).then_some(name))
        .collect()
}

pub fn series_channel_name(
    field_name: &str,
    field_key: &str,
    station_code: Option<&str>,
    key_is_identity: bool,
) -> String {
    let base = if key_is_identity && field_key != field_name {
        field_key
    } else {
        field_name
    };
    match station_code {
        Some(code) => format!("{}_{}", base, code.to_ascii_lowercase()),
        None => base.to_string(),
    }
}

pub fn series_dbdt(series: &[(f64, [f64; 3])], bucket_s: f64) -> Vec<(f64, f64)> {
    let mut ordered: Vec<(f64, [f64; 3])> = series.to_vec();
    ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut peaks: Vec<(f64, f64)> = Vec::new();
    let mut bucket_epoch = 0.0f64;
    let mut bucket_peak = f64::NEG_INFINITY;
    let mut prev: Option<(f64, [f64; 3])> = None;
    for (t, [vx, vy, vz]) in ordered {
        if let Some((pt, [px, py, pz])) = prev {
            let dt = t - pt;
            if (58.0..=62.0).contains(&dt) {
                let dx = vx - px;
                let dy = vy - py;
                let dz = vz - pz;
                let dbdt = (dx * dx + dy * dy + dz * dz).sqrt();
                let this_bucket = (t / bucket_s).floor() * bucket_s;
                if this_bucket != bucket_epoch {
                    if bucket_peak.is_finite() {
                        peaks.push((bucket_epoch, bucket_peak));
                    }
                    bucket_epoch = this_bucket;
                    bucket_peak = f64::NEG_INFINITY;
                }
                if dbdt > bucket_peak {
                    bucket_peak = dbdt;
                }
            }
        }
        prev = Some((t, [vx, vy, vz]));
    }
    if bucket_peak.is_finite() {
        peaks.push((bucket_epoch, bucket_peak));
    }
    peaks
}

#[cfg(test)]
mod dbdt_tests {
    use super::series_dbdt;
    use super::tdb_to_jd;

    #[test]
    fn tdb_to_jd_maps_the_spice_et_epoch_to_j2000() {
        assert!((tdb_to_jd(0.0) - 2_451_545.0).abs() < 1e-12);
        assert!((tdb_to_jd(86_400.0) - 2_451_546.0).abs() < 1e-12);
        assert!((tdb_to_jd(7_305.0 * 86_400.0) - 2_458_850.0).abs() < 1e-12);
    }

    #[test]
    fn series_dbdt_holds_the_peak_per_bucket() {
        let series = [
            (0.0, [0.0, 0.0, 0.0]),
            (60.0, [1.0, 0.0, 0.0]),
            (120.0, [1.0, 3.0, 0.0]),
            (180.0, [1.0, 3.0, 4.0]),
        ];
        assert_eq!(
            series_dbdt(&series, 60.0),
            vec![(60.0, 1.0), (120.0, 3.0), (180.0, 4.0)]
        );
    }

    #[test]
    fn series_dbdt_yields_no_record_across_a_long_gap() {
        let series = [(0.0, [0.0, 0.0, 0.0]), (120.0, [1.0, 0.0, 0.0])];
        assert!(series_dbdt(&series, 60.0).is_empty());
    }
}
