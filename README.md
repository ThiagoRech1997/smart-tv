# Smart TV

Uma central de mídia com cara de Smart TV, feita em Rust ([egui/eframe](https://github.com/emilk/egui)).
Ela foi pensada para o **Modo Jogo da Steam** no Bazzite/SteamOS (Steam Machine, Steam Deck,
PCs de sala), que não tem apps de streaming, e funciona também num PC Linux comum. Abre em tela
cheia e se usa de longe, com controle, teclado ou mouse.

- **Aplicativos**: YouTube (com a interface de TV), Netflix, Prime Video, Disney+, HBO Max,
  Globoplay, Spotify, Twitch e Pluto TV. Abrem em tela cheia e sem barras no navegador, instalado
  normalmente ou como Flatpak. Cada app tem um perfil próprio, então você faz login uma vez e ele
  lembra.
- **Sua mídia**: navega por Vídeos, Músicas, Fotos e Downloads. Vídeos e músicas tocam no mpv ou
  no VLC, e o arquivo escolhido mais os seguintes da pasta viram uma fila. As fotos abrem num
  visualizador próprio, com apresentação de slides.
- **Voltar ao início**: Select + Start juntos no controle fecham o app aberto (Netflix, mpv...) e
  voltam para o Smart TV.
- **Energia**: suspender, reiniciar, desligar ou voltar para a Steam.
- **Protetor de tela** com relógio em movimento, **configurações** na própria TV (navegador, zoom
  dos sites, player) e lista de apps editável (sites ou programas, como Kodi ou Moonlight).

## Instalar no Bazzite / SteamOS (Modo Jogo)

1. Vá para o **Modo Desktop**. Pela loja de apps (Bazaar/Discover), instale:
   - **Google Chrome**, o mais compatível com Netflix, Prime Video e Disney+. O Firefox também
     funciona.
   - **mpv**, para vídeos e músicas do computador.
2. Abra o **Konsole** e rode:

   ```bash
   curl -L https://github.com/ThiagoRech1997/smart-tv/releases/latest/download/smart-tv-linux-x86_64.tar.gz | tar xz
   cd smart-tv && ./install.sh
   ```

   O instalador coloca o programa em `~/.local/bin`, fecha a Steam por um instante, adiciona o
   Smart TV à biblioteca (com capa, banner e logo) e reabre a Steam.
3. Volte ao **Modo Jogo**: o Smart TV fica em **Biblioteca → Não-Steam**.

Para atualizar, repita o passo 2. Para conferir o que foi detectado (navegador, player,
controles, Steam), rode `smart-tv --info`.

## Controles

| Ação                     | Controle                     | Teclado          | Mouse                  |
|--------------------------|------------------------------|------------------|------------------------|
| Navegar                  | D-pad / analógico            | Setas            | Passar por cima / roda |
| OK                       | A (✕ no PlayStation)         | Enter / Espaço   | Clique                 |
| Voltar                   | B (○) ou Select              | Esc / Backspace  | Botão direito          |
| Energia                  | Start                        | F10              |                        |
| Fechar o app e voltar    | **Select + Start juntos**    | Home / F1        |                        |
| Tela cheia               |                              | F11              |                        |
| Sair                     |                              | Ctrl+Q           |                        |

No Modo Jogo, o botão Steam/Guide continua abrindo o menu da Steam. Fora dele, o botão Guide
também volta ao início.

### Dentro dos apps (YouTube, Netflix...)

A maioria dos sites não entende controle. Por isso, com um app aberto, o Smart TV transforma o
controle em teclado e mouse:

| Controle                              | Vira                                  |
|---------------------------------------|---------------------------------------|
| D-pad / analógico esquerdo            | Setas                                 |
| ✕ / A                                 | Enter                                 |
| ○ / B                                 | Esc                                   |
| □ / X                                 | Espaço (play/pausa)                   |
| △ / Y                                 | Página anterior (Alt+←)               |
| Analógico direito ou touchpad (PS5)   | Mouse                                 |
| R2 ou apertar o touchpad              | Clique                                |
| L1 / R1 ou dois dedos no touchpad     | Rolar a página                        |
| Select + Start juntos                 | Fecha o app e volta ao Smart TV       |

Dá para desligar isso em Configurações → Controle nos apps. O touchpad do DualSense só funciona
no Modo Jogo. No Modo Desktop, se a Steam estiver aberta e o Smart TV não tiver sido iniciado por
ela, o layout de desktop da Steam já cuida do controle, e o Smart TV não converte nada.

O controle é lido direto do `/dev/input`, então Select + Start funciona mesmo com a Netflix na
frente. Quando a Steam cria o controle virtual dela, o Smart TV segue a mesma lista de
dispositivos que a Steam passa para os jogos, para não ler cada botão duas vezes.

Num PC comum também dá para voltar com **Alt+F4**, ou criando um atalho de teclado do sistema que
rode `smart-tv`: com ele já aberto, isso funciona como o botão Home.

## Configuração

O arquivo fica em `~/.config/smart-tv/config.toml` e é criado na primeira execução. Dá para
abri-lo pela tela de Configurações. Cada bloco `[[apps]]` vira um app na tela inicial:

```toml
[[apps]]
name = "Crunchyroll"
description = "Animes"
color = "#F47521"
url = "https://www.crunchyroll.com"

[[apps]]
name = "Kodi"
description = "Central de mídia"
color = "#17B2E7"
command = "flatpak run tv.kodi.Kodi"
```

- `url`: abre o site em modo TV no navegador escolhido.
- `command`: abre um programa.
- `user_agent` (opcional): faz o site achar que é outro aparelho. O YouTube usa um user-agent de
  Smart TV para abrir o `youtube.com/tv`. Se um dia ele parar de abrir a versão de TV, troque esse
  valor.
- `browser_scale`: zoom dos sites. Também dá para mudar em Configurações → Zoom dos apps.

Os logins dos apps ficam em `~/.local/share/smart-tv/profiles/` ou, com navegador Flatpak, em
`~/.var/app/<navegador>/data/smart-tv/profiles/`.

## Num PC Linux comum

```bash
cargo run --release           # abre em tela cheia
cargo run --release -- -w     # abre em janela
./install.sh --sem-steam      # instala no menu de aplicativos (depois de cargo build --release)
```

Para abrir sozinho ao ligar o PC, copie `~/.local/share/applications/smart-tv.desktop` para
`~/.config/autostart/`.

## Limitações

- Netflix, Prime Video, Disney+ etc. são sites feitos para mouse: use o analógico direito ou o
  touchpad. O YouTube TV funciona só com o D-pad.
- No Linux, alguns serviços limitam a resolução máxima por causa do DRM do navegador.

## Desenvolvimento

```
src/
  main.rs      início, argumentos (--info, --add-to-steam), instância única
  app.rs       telas (início, mídia, fotos, configurações), navegação e desenho
  draw.rs      primitivas visuais: fontes, degradês, sombras, chips, ícones
  launcher.rs  abre navegador/programas/players (nativos ou Flatpak) e controla o app aberto
  input.rs     controles via evdev, Select + Start, filtro do controle virtual da Steam
  vinput.rs    teclado e mouse virtuais (uinput) para usar o controle nos sites
  touchpad.rs  touchpad do DualSense lido pelo hidraw
  platform.rs  detecção do Modo Jogo (gamescope) e de Flatpaks
  steam.rs     atalho não-Steam (shortcuts.vdf binário) e artes da biblioteca
  ipc.rs       socket Unix para o "botão Home" global
  media.rs     biblioteca de mídia local
  config.rs    config.toml e apps padrão
tools/steam_art.py   gera as artes de assets/steam/
```

- `cargo test` roda os testes.
- Cada tag `v*` gera, pelo GitHub Actions, um pacote compilado no Ubuntu 22.04. Ele roda em
  distros mais antigas, como o Bazzite.
- `SMART_TV_NAV=down,right,select` simula teclas ao abrir.
- `SMART_TV_SCREENSHOT=/tmp/tela.png` salva um print depois de 2 s e fecha o app.
