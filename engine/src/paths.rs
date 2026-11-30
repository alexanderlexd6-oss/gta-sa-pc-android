//! Conversión de URIs de árbol de Android (Storage Access Framework) a rutas reales.

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `content://com.android.externalstorage.documents/tree/primary%3ADownload%2FJuego` -> `/storage/emulated/0/Download/Juego`.
/// Devuelve None si no es un URI del proveedor de almacenamiento externo.
pub fn tree_uri_to_path(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("content://com.android.externalstorage.documents/tree/")?;
    let id = percent_decode(rest.split('/').next()?);
    let (volume, rel) = id.split_once(':')?;
    let rel = rel.trim_matches('/');
    let base = match volume {
        "" | "raw" => return None,
        "primary" => "/storage/emulated/0".to_string(),
        "home" => "/storage/emulated/0/Documents".to_string(),
        other => format!("/storage/{other}"),
    };
    Some(if rel.is_empty() { base } else { format!("{base}/{rel}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_with_spaces() {
        assert_eq!(
            tree_uri_to_path("content://com.android.externalstorage.documents/tree/primary%3ADownload%2FGTA%20San%20Andreas%20Virgen").as_deref(),
            Some("/storage/emulated/0/Download/GTA San Andreas Virgen")
        );
    }

    #[test]
    fn sd_card_and_document_suffix() {
        assert_eq!(
            tree_uri_to_path("content://com.android.externalstorage.documents/tree/1A2B-3C4D%3AGTASA/document/1A2B-3C4D%3AGTASA").as_deref(),
            Some("/storage/1A2B-3C4D/GTASA")
        );
    }

    #[test]
    fn rejects_other_providers_and_garbage() {
        assert_eq!(tree_uri_to_path("content://com.android.providers.downloads.documents/tree/raw%3A%2Fx"), None);
        assert_eq!(tree_uri_to_path("hola"), None);
        assert_eq!(tree_uri_to_path("content://com.android.externalstorage.documents/tree/sinvolumen"), None);
    }

    #[test]
    fn decode_handles_trailing_percent() {
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("a%zzb"), "a%zzb");
        assert_eq!(percent_decode("%C3%A1"), "á");
    }
}
