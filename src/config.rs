use eframe::egui::Color32;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// User-Agent de Smart TV: faz o youtube.com/tv abrir a interface de TV
/// (navegável só com setas/controle) em vez do site normal.
pub const TV_USER_AGENT: &str = "Mozilla/5.0 (SMART-TV; Linux; Tizen 5.0) AppleWebKit/538.1 \
     (KHTML, like Gecko) Version/5.0 NativeTVAds Safari/538.1";

const HEADER: &str = "\
# Configuração do Smart TV
#
# browser:             \"auto\", \"chrome\", \"chromium\", \"brave\", \"edge\" ou \"firefox\"
#                      (instalado normalmente ou como Flatpak)
# browser_scale:       zoom dos sites abertos pelos apps (1.0 = 100%, 1.5 = 150%)
# media_player:        \"auto\", \"mpv\", \"vlc\" ou \"system\" (player padrão do sistema)
#                      (instalado normalmente ou como Flatpak)
# screensaver_minutes: minutos sem uso até o protetor de tela (0 = desligado)
# controller_in_sites: true = com um site aberto, o controle vira teclado e mouse
#                      (setas, Enter, Esc; analógico direito/touchpad = mouse)
#
# Cada bloco [[apps]] vira um app na tela inicial, na ordem em que aparece.
#   url        -> abre o site em modo TV (tela cheia, sem barras) no navegador
#   command    -> em vez de um site, abre um programa do PC
#   user_agent -> (opcional) finge ser outro aparelho, ex.: uma Smart TV
#   color      -> cor do bloco, em hexadecimal
#
# Exemplo de programa nativo:
#   [[apps]]
#   name = \"Steam\"
#   description = \"Jogos no modo Big Picture\"
#   color = \"#1B2838\"
#   command = \"steam steam://open/bigpicture\"

";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub fullscreen: bool,
    pub browser: String,
    pub browser_scale: f32,
    pub media_player: String,
    pub screensaver_minutes: u32,
    pub controller_in_sites: bool,
    pub apps: Vec<AppEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

fn default_color() -> String {
    "#3A4256".into()
}

impl AppEntry {
    fn web(name: &str, color: &str, url: &str, description: &str) -> Self {
        Self {
            id: String::new(),
            name: name.into(),
            description: description.into(),
            color: color.into(),
            url: Some(url.into()),
            command: None,
            user_agent: None,
        }
    }

    pub fn color32(&self) -> Color32 {
        parse_color(&self.color)
    }

    /// Nome seguro para usar como pasta de perfil do navegador.
    pub fn slug(&self) -> String {
        let src = if self.id.trim().is_empty() { &self.name } else { &self.id };
        let slug: String = src
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect();
        let slug = slug.trim_matches('-').to_string();
        if slug.is_empty() { "app".into() } else { slug }
    }
}

pub fn parse_color(s: &str) -> Color32 {
    Color32::from_hex(s.trim()).unwrap_or(Color32::from_rgb(0x3A, 0x42, 0x56))
}

fn default_apps() -> Vec<AppEntry> {
    let mut youtube = AppEntry::web(
        "YouTube",
        "#FF0033",
        "https://www.youtube.com/tv",
        "Vídeos, música e lives com a interface de TV do YouTube — dá para usar só com as setas ou o controle.",
    );
    youtube.user_agent = Some(TV_USER_AGENT.into());
    vec![
        youtube,
        AppEntry::web("Netflix", "#E50914", "https://www.netflix.com/browse", "Séries, filmes e documentários."),
        AppEntry::web("Prime Video", "#00A8E1", "https://www.primevideo.com", "Filmes e séries da Amazon."),
        AppEntry::web(
            "Disney+",
            "#0E3A8C",
            "https://www.disneyplus.com/pt-br",
            "Disney, Pixar, Marvel, Star Wars e National Geographic.",
        ),
        AppEntry::web("HBO Max", "#3A2BD8", "https://play.hbomax.com", "Séries e filmes da HBO, Warner e DC."),
        AppEntry::web(
            "Globoplay",
            "#F2295B",
            "https://globoplay.globo.com",
            "Novelas, séries, jornalismo e a TV Globo ao vivo.",
        ),
        AppEntry::web("Spotify", "#1DB954", "https://open.spotify.com", "Músicas, playlists e podcasts."),
        AppEntry::web("Twitch", "#9146FF", "https://www.twitch.tv", "Lives de games e muito mais."),
        AppEntry::web("Pluto TV", "#FFE500", "https://pluto.tv/br/live-tv", "Canais de TV ao vivo, de graça."),
    ]
}

impl Default for Config {
    fn default() -> Self {
        Self {
            fullscreen: true,
            browser: "auto".into(),
            browser_scale: 1.0,
            media_player: "auto".into(),
            screensaver_minutes: 5,
            controller_in_sites: true,
            apps: default_apps(),
        }
    }
}

pub fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("smart-tv")
        .join("config.toml")
}

pub fn data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("smart-tv")
}

impl Config {
    /// Carrega o config. Se o arquivo não existe, cria um com os padrões.
    /// Se tiver erro de sintaxe, usa os padrões e devolve a mensagem de erro.
    pub fn load() -> (Self, Option<String>) {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(cfg) => (cfg, None),
                Err(e) => (
                    Config::default(),
                    Some(format!("Erro no config.toml, usando o padrão: {}", e.message())),
                ),
            },
            Err(_) => {
                let cfg = Config::default();
                if let Err(e) = cfg.save() {
                    eprintln!("smart-tv: não foi possível criar {}: {e}", path.display());
                }
                (cfg, None)
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let body = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        std::fs::write(path, format!("{HEADER}{body}"))
    }
}
