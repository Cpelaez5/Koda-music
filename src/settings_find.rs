//! The search of «Ajustes»: by the name of a setting or by the everyday words people use for it.

use super::*;
use crate::palette::{plain, score};

/// Where a setting exists.
#[derive(Clone, Copy, PartialEq)]
enum On {
    All,
    Pc,
    Phone,
    Voice,
}
use On::{All, Pc, Phone, Voice};

/// Title as it is on the page, everyday words (plain), its place (`settings-tab`), where, and
/// whether it is folded in «Avanzado».
const INDEX: &[(&str, &str, i32, On, bool)] = &[
    ("Copia de seguridad", "respaldo guardar restaurar exportar archivo cambiar equipo", 10, Pc, false),
    ("Tu perfil", "nombre foto usuario imagen cuenta", 10, All, false),
    ("Tu Koda", "recuperar palabras clave copia cambiar telefono respaldo cuenta", 10, All, false),
    ("YouTube Music", "google cuenta sesion conectar sincronizar me gusta", 10, All, false),
    ("Carpetas de música", "carpeta archivos biblioteca escanear anadir canciones", 4, All, false),
    ("Importar listas de reproducción", "spotify youtube enlace traer playlist m3u", 4, All, false),
    ("Álbumes y artistas en YouTube Music", "internet disco completo en linea", 4, All, false),
    ("Música guardada", "descargas carpeta espacio limite", 3, All, false),
    ("Guardar lo que escucho de YouTube", "descargar automatico sin conexion", 3, All, false),
    ("Formato", "mp3 m4a aac opus descargas", 3, All, false),
    ("Caché", "borrar espacio memoria lleno limpiar almacenamiento", 3, All, false),
    ("Crossfade", "fundido mezcla transicion silencio entre canciones gapless", 9, All, false),
    ("Saltar partes sin música", "intro hablada video sponsorblock", 9, All, false),
    ("Dispositivo de salida", "audifonos auriculares altavoces parlantes bocina bluetooth", 9, Pc, false),
    ("Recordar el sonido de cada salida", "efectos audifonos auriculares altavoces perfil", 9, Pc, false),
    ("Salida directa al DAC (Bit-Perfect)", "calidad hifi audiofilo sin perdida", 9, All, true),
    ("Preferir Opus en YouTube", "calidad aac formato", 9, All, true),
    ("Color de la app", "tema acento enfasis cambiar", 1, All, false),
    ("Color de énfasis según la carátula", "portada tema automatico", 1, All, false),
    ("Usar el color de énfasis de Windows", "tema sistema", 1, Pc, false),
    ("Modo rendimiento", "bateria lento animaciones fluido consumo ahorro", 1, All, false),
    ("Carátula giratoria", "vinilo disco gira portada", 1, All, false),
    ("Mostrar el agujero central", "vinilo disco portada", 1, All, false),
    ("Espectro de audio", "barras frecuencias visualizador", 5, All, false),
    ("Distribución", "pantalla completa clasica centrada", 5, All, false),
    ("Con la letra", "karaoke lyrics pantalla completa", 5, All, false),
    ("Visualizador", "escenas animadas fondo orbita", 5, All, false),
    ("Difuminar el visualizador", "borroso fondo escena", 5, All, false),
    ("Mostrar la carátula", "portada pantalla completa ocultar", 5, All, false),
    ("Al no mover el mouse", "ocultar controles pantalla completa raton", 5, Pc, false),
    ("Al no tocar la pantalla", "ocultar controles pantalla completa", 5, Phone, false),
    ("Espectro difuminado", "barras borroso resplandor", 5, All, false),
    ("Girar la carátula en pantalla completa", "vinilo disco portada", 5, All, false),
    ("Mostrar la isla dinámica", "pildora flotante ventana", 2, Pc, false),
    ("Posición", "isla dinamica lugar", 2, Pc, false),
    ("Moverla con el mouse", "isla dinamica arrastrar raton", 2, Pc, false),
    ("Espectro al desplegarla", "isla dinamica barras", 2, Pc, false),
    ("Ocultarla cuando no suena nada", "isla dinamica esconder", 2, Pc, false),
    ("Notificaciones del sistema", "avisos alertas mensajes apagar permiso permitir bloqueado android", 11, All, false),
    ("Versiones nuevas de Koda", "avisos actualizar notificaciones", 11, All, false),
    ("Discos nuevos de tus artistas", "avisos estrenos notificaciones", 11, All, false),
    ("Amigos y recomendaciones", "avisos mensajes notificaciones", 11, All, false),
    ("Invitaciones a escuchar juntos", "avisos sala notificaciones", 11, All, false),
    ("Sonido", "avisos silencio notificaciones timbre", 11, All, false),
    ("Ocultar en la pantalla bloqueada", "avisos privacidad notificaciones", 11, All, false),
    ("Horas de silencio", "no molestar noche avisos dormir", 11, All, false),
    ("Permitir control remoto en red local", "telefono mando conectar celular pin qr vincular", 8, Pc, false),
    ("Permitir que lo controlen", "anfitrion mando conectar celular pin qr vincular", 8, Phone, false),
    ("Modo Control Remoto", "mando pc conectar volumen", 8, All, false),
    ("Conexión por cable USB (desarrolladores)", "vpn adb depuracion", 8, Pc, true),
    ("Asistente de voz", "oye koda microfono hablar comandos", 6, Voice, false),
    ("Al abrir Koda", "iniciar sorprendeme arranque reproducir", 0, All, false),
    ("Abrir archivos de audio con Koda", "predeterminado doble clic mp3", 0, Pc, false),
    ("Estadísticas de escucha", "historial privacidad", 0, All, false),
    ("Borrar historial de escucha", "privacidad estadisticas eliminar", 0, All, false),
    ("Guía de inicio", "tutorial ayuda empezar bienvenida", 0, All, false),
    ("Reproducción en segundo plano", "cerrar ventana bandeja minimizar", 0, Pc, false),
    ("Buscar actualizaciones automáticamente", "version nueva actualizar", 7, All, false),
];

const HITS: usize = 8;

/// What `score` gives when every word asked for is there; less is a piece in the middle of one
/// («dac» in «recomendaciones»).
const WORD: u32 = 50;

fn whole(text: &str, needle: &str) -> u32 {
    Some(score(text, needle)).filter(|points| *points >= WORD).unwrap_or(0)
}

fn find(text: &str, pc: bool, voice: bool) -> Vec<&'static (&'static str, &'static str, i32, On, bool)> {
    let needle = plain(text.trim());
    let here = |on: On| match on {
        All => true,
        Pc => pc,
        Phone => !pc,
        Voice => voice,
    };
    let mut found: Vec<_> = INDEX
        .iter()
        .filter(|entry| here(entry.3))
        .map(|entry| (whole(&plain(entry.0), &needle).max(whole(entry.1, &needle) * 3 / 4), entry))
        .filter(|(points, _)| *points > 0)
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(HITS).map(|(_, entry)| entry).collect()
}

impl App {
    pub(crate) fn settings_search(&self, text: &str) {
        let Some(ui) = self.ui() else { return };
        let sections = ui.global::<Sections>();
        let hits: Vec<SettingHit> = find(text, cfg!(not(target_os = "android")), ui.get_voice_available())
            .into_iter()
            .map(|&(title, _, tab, _, deep)| SettingHit { title: title.into(), place: sections.invoke_name(sections.invoke_of(tab)), tab, deep })
            .collect();
        ui.global::<SettingsFind>().set_hits(ModelRc::new(VecModel::from(hits)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(text: &str) -> &'static str {
        find(text, true, true).first().map_or("", |e| e.0)
    }

    #[test]
    fn everyday_words_find_the_setting() {
        assert_eq!(first("batería"), "Modo rendimiento");
        assert_eq!(first("carpeta"), "Carpetas de música");
        assert_eq!(first("no molestar"), "Horas de silencio");
        assert_eq!(first("CACHE"), "Caché");
        assert!(find("dac", true, true).iter().all(|e| e.0 != "Amigos y recomendaciones"));
        assert_eq!(first("volumen"), "Modo Control Remoto");
        assert_eq!(first("spotify"), "Importar listas de reproducción");
        assert!(find("avisos", true, true).len() > 4);
        assert!(find("", true, true).is_empty() && find("   ", true, true).is_empty() && find("zzzz", true, true).is_empty());
        assert!(find("isla", false, false).is_empty(), "the phone has no island");
        assert!(find("oye koda", false, false).is_empty());
    }

    /// A setting that is not here cannot be found, and one that is no longer on the page leads nowhere.
    #[test]
    fn the_search_knows_every_setting_and_no_other() {
        let page = include_str!("../ui/app.slint");
        let from = page.find("component SettingsView inherits").unwrap();
        let view = &page[from..from + page[from..].find("export component SpectrumBars").unwrap()];
        for entry in INDEX {
            assert!(page.contains(&format!("\"{}\"", entry.0)), "not on the page: {}", entry.0);
        }
        for row in view.split("SettingRow {").skip(1) {
            let Some(title) = row.split_once("title: \"").filter(|(before, _)| before.trim().is_empty()).and_then(|(_, t)| t.split('"').next()) else { continue };
            // «Volumen de <the other device>»: there only while something is being controlled.
            if row.contains(&format!("title: \"{title}\" + ")) {
                continue;
            }
            // There only while the phone blocks the notices; its words lead to the row above it.
            if title == "Android los tiene bloqueados" {
                assert_eq!(first("bloqueado"), "Notificaciones del sistema");
                continue;
            }
            assert!(INDEX.iter().any(|e| e.0 == title), "not in the search: {title}");
        }
    }
}
