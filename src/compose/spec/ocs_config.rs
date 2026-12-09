//! The values of the scaffolded `ocs/climate-service.yaml`, and the
//! `--ocs-*` flags that give them.

/// Values for the scaffolded `ocs/climate-service.yaml`.
///
/// Everything but `example` comes from the `--ocs-*` flags; without them the
/// file is the Laos example, the country of the DHIS2 demo database chap-devops
/// seeds, and `example` is what says so - in the file, and to `chap-devops doctor`.
#[derive(Debug, Clone)]
pub struct OcsConfigSpec {
    /// STAC catalog id, derived from the name.
    pub id: String,
    /// Human-readable instance name.
    pub name: String,
    /// Name of the spatial extent: the country or region.
    pub extent_name: String,
    /// `xmin, ymin, xmax, ymax`, already formatted.
    pub bbox: String,
    /// ISO 3166-1 alpha-3 country code.
    pub country_code: String,
    /// Whether these are the example values rather than someone's own.
    pub example: bool,
}

impl Default for OcsConfigSpec {
    /// Laos, so climate data ingested by an OCS beside the demo DHIS2 covers
    /// the provinces that DHIS2 holds case data for.
    fn default() -> OcsConfigSpec {
        OcsConfigSpec {
            id: "laos-climate-service".to_string(),
            name: "Laos Climate Service".to_string(),
            extent_name: "Laos".to_string(),
            bbox: "100.0, 13.9, 107.7, 22.5".to_string(),
            country_code: "LAO".to_string(),
            example: true,
        }
    }
}

/// Whether one field of a scaffold was given on the command line.
///
/// Kept as three independent options rather than all-or-nothing: someone who
/// only knows the country code still gets it into the file, and the fields
/// they did not give stay the example's, which the note still points at.
#[derive(Debug, Clone, Default)]
pub struct OcsConfigRequest {
    pub name: Option<String>,
    pub country_code: Option<String>,
    pub bbox: Option<String>,
}

impl OcsConfigRequest {
    /// Whether anything at all was asked for.
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.country_code.is_none() && self.bbox.is_none()
    }

    /// The scaffold these flags describe, filling the gaps from the example.
    pub fn into_spec(self) -> OcsConfigSpec {
        let example = self.is_empty();
        let mut spec = OcsConfigSpec {
            example,
            ..OcsConfigSpec::default()
        };
        if let Some(name) = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            spec.extent_name = name.to_string();
            spec.name = format!("{name} Climate Service");
            spec.id = slug(&spec.name);
        }
        if let Some(code) = self
            .country_code
            .as_deref()
            .map(str::trim)
            .filter(|c| !c.is_empty())
        {
            spec.country_code = code.to_ascii_uppercase();
        }
        if let Some(bbox) = self.bbox.as_deref() {
            spec.bbox = bbox
                .split(',')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(", ");
        }
        spec
    }
}

/// `--ocs-bbox`: four numbers in degrees, `xmin,ymin,xmax,ymax`, each
/// minimum below its maximum. The value comes back as it was given.
pub fn parse_bbox(text: &str) -> std::result::Result<String, String> {
    let numbers: Vec<f64> = text
        .split(',')
        .map(|part| part.trim().parse::<f64>())
        .collect::<std::result::Result<_, _>>()
        .map_err(|_| {
            format!("`{text}` is not four numbers; give xmin,ymin,xmax,ymax in degrees")
        })?;
    let [xmin, ymin, xmax, ymax] = numbers[..] else {
        return Err(format!(
            "`{text}` is not four numbers; give xmin,ymin,xmax,ymax in degrees"
        ));
    };
    let inside = |v: f64, limit: f64| v.is_finite() && v.abs() <= limit;
    if !(inside(xmin, 180.0) && inside(xmax, 180.0) && inside(ymin, 90.0) && inside(ymax, 90.0)) {
        return Err(format!(
            "`{text}` is outside -180..180 (x) or -90..90 (y) degrees"
        ));
    }
    if xmin >= xmax || ymin >= ymax {
        return Err(format!(
            "`{text}` has a minimum that is not below its maximum; the order is \
             xmin,ymin,xmax,ymax"
        ));
    }
    Ok(text.to_string())
}

/// `--ocs-country`: an ISO 3166-1 alpha-3 code, three letters.
pub fn parse_country_code(text: &str) -> std::result::Result<String, String> {
    let code = text.trim();
    if code.len() == 3 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        return Ok(code.to_ascii_uppercase());
    }
    Err(format!(
        "`{text}` is not an ISO 3166-1 alpha-3 code; give three letters, such as LAO"
    ))
}

/// `Sierra Leone Climate Service` -> `sierra-leone-climate-service`.
fn slug(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}
