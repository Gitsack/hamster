//! Language codes from files, tags and providers in one spelling.
//! `ger`, `deu`, `de` and `German` all become `de`. Regions stay: `pt-br`.

/// Two-letter code, three-letter codes and English name.
const KNOWN: &[(&str, &[&str], &str)] = &[
    ("ar", &["ara"], "arabic"),
    ("bg", &["bul"], "bulgarian"),
    ("bs", &["bos"], "bosnian"),
    ("ca", &["cat"], "catalan"),
    ("cs", &["ces", "cze"], "czech"),
    ("da", &["dan"], "danish"),
    ("de", &["deu", "ger"], "german"),
    ("el", &["ell", "gre"], "greek"),
    ("en", &["eng"], "english"),
    ("es", &["spa"], "spanish"),
    ("et", &["est"], "estonian"),
    ("eu", &["eus", "baq"], "basque"),
    ("fa", &["fas", "per"], "persian"),
    ("fi", &["fin"], "finnish"),
    ("fr", &["fra", "fre"], "french"),
    ("gl", &["glg"], "galician"),
    ("he", &["heb"], "hebrew"),
    ("hi", &["hin"], "hindi"),
    ("hr", &["hrv"], "croatian"),
    ("hu", &["hun"], "hungarian"),
    ("id", &["ind"], "indonesian"),
    ("is", &["isl", "ice"], "icelandic"),
    ("it", &["ita"], "italian"),
    ("ja", &["jpn"], "japanese"),
    ("ko", &["kor"], "korean"),
    ("lt", &["lit"], "lithuanian"),
    ("lv", &["lav"], "latvian"),
    ("mk", &["mkd", "mac"], "macedonian"),
    ("ms", &["msa", "may"], "malay"),
    ("nl", &["nld", "dut"], "dutch"),
    ("no", &["nor", "nob", "nno"], "norwegian"),
    ("pl", &["pol"], "polish"),
    ("pt", &["por"], "portuguese"),
    ("ro", &["ron", "rum"], "romanian"),
    ("ru", &["rus"], "russian"),
    ("sk", &["slk", "slo"], "slovak"),
    ("sl", &["slv"], "slovenian"),
    ("sq", &["sqi", "alb"], "albanian"),
    ("sr", &["srp"], "serbian"),
    ("sv", &["swe"], "swedish"),
    ("ta", &["tam"], "tamil"),
    ("te", &["tel"], "telugu"),
    ("th", &["tha"], "thai"),
    ("tr", &["tur"], "turkish"),
    ("uk", &["ukr"], "ukrainian"),
    ("vi", &["vie"], "vietnamese"),
    ("zh", &["zho", "chi"], "chinese"),
];

/// Codes offered when searching.
pub fn all() -> Vec<&'static str> {
    KNOWN.iter().map(|(code, ..)| *code).collect()
}

/// The shared spelling of a language this list knows, by code or English name.
pub fn known(text: &str) -> Option<String> {
    let text = text.trim().to_ascii_lowercase().replace('_', "-");
    let (base, region) = match text.split_once('-') {
        Some((base, region)) => (base, Some(region)),
        None => (text.as_str(), None),
    };
    if region.is_some_and(|r| !(2..=4).contains(&r.len()) || !r.bytes().all(is_alnum)) {
        return None;
    }
    let (code, ..) = KNOWN
        .iter()
        .find(|(two, three, name)| *two == base || three.contains(&base) || *name == base)?;
    Some(match region {
        Some(region) => format!("{code}-{region}"),
        None => (*code).to_owned(),
    })
}
fn is_alnum(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
}

/// Like [`known`], but keeps other well-formed codes. `und` when there is none.
pub fn code(text: &str) -> String {
    known(text).unwrap_or_else(|| {
        let text = text.trim().to_ascii_lowercase();
        if (2..=12).contains(&text.len())
            && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            text
        } else {
            "und".to_owned()
        }
    })
}

/// `pt` accepts `pt-br`. `pt-br` accepts only itself.
pub fn accepts(wanted: &str, found: &str) -> bool {
    wanted == found
        || found
            .split_once('-')
            .is_some_and(|(base, _)| base == wanted)
}

/// Position in the preferred list. Other languages come last.
pub fn rank(preferred: &[String], found: &str) -> usize {
    preferred
        .iter()
        .position(|wanted| accepts(wanted, found))
        .unwrap_or(usize::MAX)
}

/// Encoding of old files without a byte order mark that are not UTF-8.
pub fn legacy(language: &str) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match language.split('-').next().unwrap_or_default() {
        "bs" | "cs" | "hr" | "hu" | "pl" | "ro" | "sk" | "sl" | "sq" => WINDOWS_1250,
        "bg" | "mk" | "ru" | "sr" | "uk" => WINDOWS_1251,
        "el" => WINDOWS_1253,
        "tr" => WINDOWS_1254,
        "he" => WINDOWS_1255,
        "ar" | "fa" => WINDOWS_1256,
        "et" | "lt" | "lv" => WINDOWS_1257,
        "vi" => WINDOWS_1258,
        "th" => WINDOWS_874,
        "ja" => SHIFT_JIS,
        "ko" => EUC_KR,
        "zh" => GB18030,
        _ => WINDOWS_1252,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_spelling_for_every_source() {
        for text in ["ger", "deu", "de", "DE", "German"] {
            assert_eq!(code(text), "de");
        }
        assert_eq!(code("pt_BR"), "pt-br");
        assert_eq!(code("zxx"), "zxx");
        assert_eq!(code("<b>"), "und");
        assert_eq!(known("Commentary"), None);
        assert!(accepts("pt", "pt-br") && !accepts("pt-br", "pt"));
        let preferred = ["de".to_owned(), "pt".to_owned()];
        assert_eq!(rank(&preferred, "pt-br"), 1);
        assert_eq!(rank(&preferred, "en"), usize::MAX);
    }
}
