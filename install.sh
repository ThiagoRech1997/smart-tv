#!/usr/bin/env bash
# Instala o Smart TV para o usuário atual e adiciona à biblioteca da Steam.
#
# No Bazzite/SteamOS rode no Modo Desktop (Konsole):   ./install.sh
# Só instalar, sem mexer na Steam:                      ./install.sh --sem-steam
set -euo pipefail

cd "$(dirname "$(readlink -f "$0")")"

if [[ -x ./smart-tv ]]; then
    BIN=./smart-tv                      # pacote baixado do GitHub
elif [[ -x ./target/release/smart-tv ]]; then
    BIN=./target/release/smart-tv       # código-fonte compilado com cargo
else
    echo "Não achei o programa smart-tv. Baixe a versão pronta em Releases ou rode: cargo build --release" >&2
    exit 1
fi

DEST="$HOME/.local/bin/smart-tv"
echo "→ Instalando em $DEST"
install -Dm755 "$BIN" "$DEST"

echo "→ Criando o atalho no menu de aplicativos"
install -Dm644 assets/steam/icon.png "$HOME/.local/share/icons/hicolor/256x256/apps/smart-tv.png"
mkdir -p "$HOME/.local/share/applications"
sed "s|^Exec=.*|Exec=$DEST|" assets/smart-tv.desktop > "$HOME/.local/share/applications/smart-tv.desktop"

if [[ "${1:-}" == "--sem-steam" ]]; then
    echo "Pronto! Abra pelo menu de aplicativos ou rode: smart-tv"
    exit 0
fi

if [[ "${XDG_CURRENT_DESKTOP:-}" == *gamescope* ]]; then
    echo "Você está no Modo Jogo: fechar a Steam aqui encerraria a sessão." >&2
    echo "Vá para o Modo Desktop e rode o install.sh de novo." >&2
    exit 1
fi

reopen=0
if pgrep -x steam >/dev/null; then
    echo "→ Fechando a Steam para adicionar o atalho (ela será reaberta)…"
    steam -shutdown >/dev/null 2>&1 || flatpak run com.valvesoftware.Steam -shutdown >/dev/null 2>&1 || true
    for _ in $(seq 1 60); do
        pgrep -x steam >/dev/null || break
        sleep 1
    done
    if pgrep -x steam >/dev/null; then
        echo "A Steam não fechou sozinha. Feche-a e rode o install.sh de novo." >&2
        exit 1
    fi
    reopen=1
fi

echo "→ Adicionando à biblioteca da Steam"
"$DEST" --add-to-steam

if [[ $reopen == 1 ]]; then
    echo "→ Reabrindo a Steam"
    if command -v steam >/dev/null; then
        setsid steam >/dev/null 2>&1 &
    else
        setsid flatpak run com.valvesoftware.Steam >/dev/null 2>&1 &
    fi
fi

echo
echo "Pronto! No Modo Jogo, o Smart TV fica em Biblioteca → Não-Steam."
echo "Para conferir o que foi detectado (navegador, player, controles): smart-tv --info"
