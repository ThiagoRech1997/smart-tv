# Smart TV

Interface de Smart TV para o PC, feita em Rust ([egui/eframe](https://github.com/emilk/egui)).
Abre em tela cheia e é usada de longe, com teclado, controle de videogame ou mouse.

- **Aplicativos**: YouTube (com a interface de TV), Netflix, Prime Video, Disney+, HBO Max,
  Globoplay, Spotify, Twitch e Pluto TV. Abrem em modo quiosque no navegador, em tela cheia e sem
  barras. Cada app tem um perfil próprio, então você faz login uma vez e ele lembra.
- **Sua mídia**: navega por Vídeos, Músicas, Fotos e Downloads. Vídeos e músicas tocam no mpv ou
  no VLC, e o arquivo escolhido mais os seguintes da pasta viram uma fila. As fotos abrem num
  visualizador próprio, com apresentação de slides.
- **Botão Home**: o botão Guide/PS/Xbox do controle fecha o app aberto e volta para o início.
- **Energia**: suspender, reiniciar, desligar ou sair.
- **Protetor de tela** com relógio em movimento, **configurações** na própria TV e lista de apps
  editável (sites ou programas do PC, como a Steam).

## Rodar

Precisa de Rust, de um navegador (Google Chrome é o mais compatível com streaming; também servem
Chromium, Brave, Edge e Firefox) e, de preferência, do mpv:

```bash
sudo dnf install mpv          # player para vídeos e músicas locais
cargo run --release           # abre em tela cheia
cargo run --release -- -w     # abre em janela
```

## Instalar

```bash
cargo build --release
install -Dm755 target/release/smart-tv ~/.local/bin/smart-tv
install -Dm644 assets/smart-tv.desktop ~/.local/share/applications/smart-tv.desktop
```

Para abrir sozinho ao ligar o PC, como uma TV:

```bash
install -Dm644 assets/smart-tv.desktop ~/.config/autostart/smart-tv.desktop
```

## Controles

| Ação           | Teclado              | Controle               | Mouse            |
|----------------|----------------------|------------------------|------------------|
| Navegar        | Setas                | D-pad / analógico      | Passar por cima / roda |
| OK             | Enter / Espaço       | A (✕ no PlayStation)   | Clique           |
| Voltar         | Esc / Backspace      | B (○) / Select         | Botão direito    |
| Início         | Home / F1            | Guide / PS / Xbox      |                  |
| Energia        | F10                  | Start / Options        |                  |
| Tela cheia     | F11                  |                        |                  |
| Sair           | Ctrl+Q               |                        |                  |

### Voltar para o Smart TV de dentro de um app

Com um app aberto (Netflix, mpv etc.) há três jeitos de voltar:

1. **Botão Home do controle**: funciona mesmo com o navegador na frente, porque o controle é lido
   direto do `/dev/input`.
2. **Alt+F4**: fecha o app, e o Smart TV volta a aparecer.
3. **Atalho global**: rodar `smart-tv` com ele já aberto funciona como o botão Home, ou seja, fecha
   o app e volta para o início. No GNOME, crie um atalho em *Configurações → Teclado → Atalhos
   personalizados* com o comando `smart-tv` (por exemplo, Super+Home). O mesmo atalho também
   abre o Smart TV quando ele está fechado.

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
name = "Steam"
description = "Jogos no modo Big Picture"
color = "#1B2838"
command = "steam steam://open/bigpicture"
```

- `url`: abre o site em modo TV no navegador escolhido.
- `command`: abre um programa do PC.
- `user_agent` (opcional): faz o site achar que é outro aparelho. O YouTube usa um user-agent de
  Smart TV para abrir o `youtube.com/tv`. Se um dia ele parar de abrir a versão de TV, troque esse
  valor.

Os perfis dos navegadores (logins dos apps) ficam em `~/.local/share/smart-tv/profiles/`.

## Limitações

- Netflix, Prime Video, Disney+ etc. são sites. No modo quiosque algumas telas ainda pedem mouse.
  O YouTube TV funciona 100% com setas ou controle.
- No Linux, alguns serviços limitam a resolução máxima por causa do DRM do navegador.
- No Wayland, um app não pode "roubar" o foco. Por isso, ao fechar um app, o Smart TV reaparece
  porque fica atrás dele em tela cheia.

## Estrutura

```
src/
  main.rs      início, argumentos, instância única
  app.rs       telas (início, mídia, fotos, configurações), navegação e desenho
  draw.rs      primitivas visuais: fontes, degradês, sombras, chips, ícones
  launcher.rs  abre navegador/programas/players e controla o app em execução
  input.rs     comandos de navegação e controles via evdev
  ipc.rs       socket Unix para o "botão Home" global
  media.rs     biblioteca de mídia local
  config.rs    config.toml e apps padrão
```

Para desenvolvimento: `SMART_TV_NAV=down,right,select` simula teclas ao abrir, e
`SMART_TV_SCREENSHOT=/tmp/tela.png` salva um print depois de 2 s e fecha o app.
