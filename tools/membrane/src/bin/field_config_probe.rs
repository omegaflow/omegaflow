use omegaflow::archivar::{
    Aperture, Extract, SourceField, SourceExtract, TauSource, field_config_from, parse_sources,
    resolve_field_configs,
};

fn fail(message: &str) -> ! {
    eprintln!("field_config_probe: {message}");
    std::process::exit(1);
}

fn main() {
    let content = "accessURL https://example.org/x\n\
                   ttl 60\n\
                   on earth 0 0 0 datum=WGS84\n\
                   observedProperty cf:air_temperature JADES-GS-z10-0/data_f090w.0.mean Jy\n";
    let mut sources = parse_sources(content);
    if sources.len() != 1 {
        fail("the probe block did not parse into one source");
    }
    let source = &mut sources[0];
    if source.definition_id.is_none() {
        fail("the parser dropped the definition_id");
    }
    let field = match source.extracts.first() {
        Some(Extract::Field(fc)) => fc.clone(),
        _ => fail("the observed property is not a field extract"),
    };
    if field.tau_src != TauSource::Pending || field.tau != 0.0 {
        fail("the parser fabricated a tau instead of leaving it pending");
    }
    if field.freq != 0.0 || field.aperture != Aperture::None {
        fail("the parser fabricated model values");
    }

    source.definition_id = Some("18dbb3c8a6c3062e".to_string());
    resolve_field_configs(source);
    let resolved = match source.extracts.first() {
        Some(Extract::Field(fc)) => fc,
        _ => fail("the field extract vanished"),
    };
    if (resolved.freq - 3.323078e+14).abs() > 1.0 {
        fail("the membrane did not resolve the band frequency from the definition row");
    }
    if resolved.tau_src != TauSource::Pending || resolved.tau != 0.0 {
        fail("the membrane fabricated a tau where the definition row has none");
    }
    if resolved.aperture != Aperture::None {
        fail("the membrane fabricated an aperture where the definition row has none");
    }

    let mut missing = match parse_sources(
        "accessURL https://example.org/y\n\
         ttl 60\n\
         on earth 0 0 0 datum=WGS84\n\
         observedProperty cf:air_temperature missing_key K\n",
    )
    .pop()
    {
        Some(block) => block,
        None => fail("the missing-row probe block did not parse"),
    };
    resolve_field_configs(&mut missing);
    let missing_field = match missing.extracts.first() {
        Some(Extract::Field(fc)) => fc,
        _ => fail("the missing-row field extract vanished"),
    };
    if missing_field.freq != 0.0
        || missing_field.aperture != Aperture::None
        || missing_field.tau_src != TauSource::Pending
    {
        fail("a missing definition row produced a fabricated model value");
    }

    let measurement = SourceField {
        key: "wind_speed".to_string(),
        name: "wind_speed".to_string(),
        unit: "m/s".to_string(),
        extract: SourceExtract::Field,
        where_clause: None,
        source_column: Some(0),
        source_key: None,
        alt_offset: None,
        alt_min_offset: None,
        alt_max_offset: None,
    };
    let fc = field_config_from(&measurement);
    if fc.key != "wind_speed" || fc.name != "wind_speed" || fc.unit != "m/s" {
        fail("field_config_from lost the measurement fields");
    }

    println!("field_config_probe: measurement only in parser, model resolved by membrane");
}
