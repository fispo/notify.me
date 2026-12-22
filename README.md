<p align="center">
  <a href="https://fispo.github.io/notify.me/assets/companion-overview.webm">
    <img src="docs/assets/companion-banner.gif" alt="Companion — Overview da Aplicação" width="100%" />
  </a>
</p>

<p align="center">
  <a href="https://fispo.github.io/notify.me/"><strong>🌐 Landing Page</strong></a> ·
  <a href="https://fispo.github.io/notify.me/assets/companion-overview.webm"><strong>▶ Vídeo completo em HD (30 fps)</strong></a> ·
  <a href="https://github.com/fispo/notify.me/releases/latest"><strong>⬇ Baixar Instalador (Windows)</strong></a>
</p>

# Companion — Notificações, Relógio, Mídias e Programas do PC no Celular

O **Companion** é um aplicativo nativo para **Windows** escrito em **Rust** que espelha no celular (conectado por cabo USB via `adb reverse`) as notificações do Windows sobre o **plano de fundo da área de trabalho**, adapta automaticamente ao **tema do Windows** (claro/escuro + cor de destaque), exibe um **relógio com a capa da música tocando e controles de mídia**, e permite **abrir programas do PC** — tudo a partir de um **instalador Windows (`CompanionSetup.exe`)**, sem scripts `.bat` nem Python.

```
Notificações do Windows (wpndatabase.db)      ─┐
Tema, Accent & Wallpaper (Win32 / Registro)    ├─► Companion (Rust + Bandeja do Sistema)
Mídias (WinRT GSMTC) + Volume (Core Audio)     │        │  USB — adb reverse tcp:8100 tcp:8100
Programas do PC (Shell COM / config.json)     ─┘        ▼
                                                 App PWA no celular (SSE ao vivo)
```

---

## Recursos

1. **Adaptação automática ao tema e papel de parede do Windows**
   - Detecta automaticamente **Modo Claro / Escuro** (`AppsUseLightTheme`) e a **Cor de Destaque (Accent Color)** do Windows.
   - Usa o **plano de parede da área de trabalho** como fundo da central de notificações (com *scrim* translúcido para manter excelente legibilidade).
   - Atualiza em tempo real via SSE caso você troque o tema ou o wallpaper no Windows.
2. **Relógio + Controles de Mídia com capa ao fundo**
   - Widget na tela principal com hora (`HH:MM:SS`), data, capa da música ao fundo, título/artista e botões **anterior**, **reproduzir/pausar** e **próxima**.
   - **Modo Relógio em tela cheia** (*StandBy*) responsivo também em orientação horizontal.
   - Permanece visível mesmo quando a mídia está pausada.
3. **Espelho de notificações ao vivo**
   - Ícone real do app, título, corpo, hora relativa, preview com *lightbox* e vibração leve para novas notificações.
4. **Menu de Mídias & Volume**
   - Volume principal do PC e volume individual por aplicativo, além de controle de todas as sessões ativas.
5. **Menu de Contexto — Programas do PC**
   - Descoberta nativa do Menu Iniciar via Shell COM (`FOLDERID_AppsFolder`), busca sem acentos, favoritos e abertura segura por allowlist.
6. **Bandeja do Sistema (System Tray)**
   - Roda discretamente ao lado do relógio do Windows com menu:
     - **Abrir Companion**
     - **Conectar celular (USB)**
     - **Iniciar com o Windows**
     - **Sair**

---

## Para usuários finais (sem scripts)

1. Acesse a **Landing Page** ou a aba **Releases** do repositório no GitHub e baixe o **`CompanionSetup.exe`**.
2. Execute o instalador (ele já inclui o executável `companion.exe` em Rust com interface embutida e o `adb`).
   - Escolha se deseja criar atalho na Área de Trabalho e iniciar com o Windows.
3. No celular Android, ative a **Depuração USB** (*Configurações → Sobre o telefone → toque 7× em Número da versão → Opções do desenvolvedor → Depuração USB*) e conecte o cabo USB ao PC.
4. Clique com o botão direito no ícone do **Companion** na bandeja do Windows e escolha **Conectar celular (USB)**.
5. Na primeira abertura pelo Chrome do celular, toque em **Instalar app** para usá-lo em tela cheia.

---

## Compilar o instalador a partir do GitHub

### Opção A — Localmente (Windows)

Pré-requisitos:
- Rust / Cargo (`winget install Rustlang.Rustup`)
- Inno Setup 6 (`winget install JRSoftware.InnoSetup`)
- Visual Studio 2022 Build Tools (C++)

```powershell
git clone https://github.com/fispo/notify.me.git
cd notify.me
.\installer\build-installer.ps1
```

Saída gerada:
- `dist\CompanionSetup.exe`
- `dist\SHA256SUMS.txt`

### Opção B — Automático via GitHub Actions

O repositório já inclui dois workflows prontos:
- **`.github/workflows/release.yml`**: ao criar e enviar uma tag `v*` (ex.: `git tag v2.1.0 && git push origin v2.1.0`), roda `cargo test`, compila em `--release`, baixa o `adb`, gera `CompanionSetup.exe` + `SHA256SUMS.txt` e publica automaticamente uma **GitHub Release**.
- **`.github/workflows/pages.yml`**: publica a landing page da pasta **`docs/`** no **GitHub Pages** automaticamente em pushes para `main`.

> Para ativar a landing page no GitHub: **Settings → Pages → Build and deployment → Source: GitHub Actions**.

---

## Estrutura do projeto

| Caminho | Função |
|---|---|
| `src/main.rs` | Entrada GUI/CLI (`serve [--open] [--autostart] [--no-tray]` e `connect`), instância única e bandeja do sistema |
| `src/theme.rs` | Detecção nativa de tema claro/escuro, Accent Color e papel de parede da área de trabalho |
| `src/tray.rs` | Ícone nativo na bandeja do Windows, menu de contexto, balões e autostart |
| `src/notifications.rs` | Leitura somente-leitura de `wpndatabase.db` e parse XML seguro |
| `src/media.rs` | WinRT GSMTC + Core Audio (com fallback via `SendInput`) |
| `src/launcher.rs` | Descoberta nativa Shell COM, favoritos e allowlist |
| `src/adb.rs` | Conexão USB via `adb reverse` (CLI, bandeja e API) |
| `src/security.rs` | Guard `Host`/CSRF, CSP, bloqueio UNC/extensão e anti-SSRF com *DNS pinning* |
| `src/server.rs` | Axum HTTP/SSE com assets `static/` embutidos no binário |
| `static/` | Interface PWA (`index.html`, `style.css`, `app.js`, `sw.js`, `manifest.webmanifest`, `icons/`) |
| `installer/Companion.iss` | Script Inno Setup 6 para `CompanionSetup.exe` |
| `installer/build-installer.ps1` | Compila o projeto e empacota o instalador localmente |
| `docs/` | Landing page do projeto (GitHub Pages) |
| `.github/workflows/` | Pipelines automáticos de Release (`release.yml`) e Pages (`pages.yml`) |
| `tests/api_tests.rs` | Testes unitários e de integração |

---

## Configuração (`config.json`)

Quando executado a partir do código-fonte, usa `config.json` na raiz do projeto. Quando instalado via `CompanionSetup.exe`, salva em `%APPDATA%\Companion\config.json`.

```json
{
  "port": 8100,
  "poll_seconds": 1.0,
  "max_items": 60,
  "title": "Companion",
  "pinned_apps": ["Spotify.exe", "Chrome"],
  "programs": []
}
```

---

## Endpoints HTTP / SSE

| Rota                                         | Descrição                                                                  |
| -------------------------------------------- | -------------------------------------------------------------------------- |
| `GET /`                                      | Interface web / PWA                                                        |
| `GET /api/theme`                             | Tema atual do Windows (`mode`, `accent`, `has_wallpaper`, `wallpaper_url`) |
| `GET /api/theme/wallpaper`                   | Plano de parede atual da área de trabalho                                  |
| `GET /api/notifications`                     | Lista atual de notificações                                                |
| `GET /api/image?key=<id>&kind=preview\|icon` | Imagens das notificações                                                   |
| `GET /api/media`                             | Sessões de mídia ativas e volume                                           |
| `GET /api/media/thumb?id=<id>`               | Capa da faixa                                                              |
| `POST /api/media/control`                    | `{ id?, action: "play_pause"\|"play"\|"pause"\|"next"\|"previous" }`       |
| `POST /api/media/volume`                     | `{ action: "set"\|"step"\|"toggle_mute", level?, delta?, pid? }`           |
| `GET /api/programs?q=&refresh=0\|1`          | Lista de programas (`pinned`, `all`, `total`)                              |
| `POST /api/programs/launch`                  | `{ id }` — abre programa da allowlist                                      |
| `POST /api/programs/pin`                     | `{ id, pinned }` — fixa/desafixa favorito                                  |
| `POST /api/adb/connect`                      | Aciona conexão USB via `adb reverse`                                       |
| `GET /api/stream`                            | SSE com eventos `theme`, `snapshot` e `media`                              |
| `GET /api/health`                            | Diagnóstico completo                                                       |

---

## Testes

```powershell
cargo test
```
