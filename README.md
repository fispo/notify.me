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

# Companion — Seu PC Windows na palma da mão

O **Companion** transforma seu celular Android em uma **segunda tela prática para o computador**, conectada apenas pelo cabo USB. Você acompanha suas notificações, vê um relógio com a capa da música que está tocando, controla o volume e executa ações rápidas no PC — **sem criar conta, sem nuvem e sem configurar scripts**.

---

## O que você pode fazer com o Companion

- **Ver suas notificações do PC no celular** — mensagens e avisos do Windows aparecem na hora, com filtro de busca e botão para dispensar os que já viu.
- **Relógio com a capa da música** — mostra a hora e a data sobre a capa do álbum que está tocando (no card inicial ou em **tela cheia**, ideal para deixar o celular apoiado na mesa).
- **Controlar músicas e volume** — troque de faixa, pause/retome e ajuste tanto o volume geral do PC quanto o volume de cada aplicativo separadamente.
- **Ações rápidas do PC** — veja o uso de memória, bateria (em notebooks) e há quanto tempo o PC está ligado; **bloqueie o PC** (com confirmação em 2 toques para evitar clique acidental) ou **desligue o monitor** pelo celular.
- **Abrir programas do PC** — pesquise seus aplicativos instalados no Menu Iniciar e fixe seus favoritos com uma estrela (★).
- **Visual igual ao seu Windows** — acompanha automaticamente o **Modo Claro ou Escuro**, a **cor de destaque** e usa o **papel de parede da sua área de trabalho** ao fundo.

---

## Guia rápido dos ícones na tela

No topo do aplicativo, cada ícone tem uma função direta:

| Ícone | Nome | O que faz |
| :---: | :--- | :--- |
| **🕒** | Relógio | Abre o relógio em tela cheia com a capa da música e controles rápidos. |
| **🎵** | Mídias e Volume | Abre o menu para ajustar o volume do PC/por app e controlar músicas abertas (um ponto verde indica áudio tocando). |
| **⚡** | Ações Rápidas | Permite **Bloquear PC** (2 toques), **Desligar Monitor** ou **Conectar Celular (USB)**. |
| **⊞** | Programas do PC | Abre a lista de programas do Menu Iniciar para buscar, favoritar e iniciar no computador. |
| **🟢** | Ao vivo | Mostra se o celular está conectado ao PC em tempo real. |

---

## Como instalar e começar (4 passos simples)

Você **não precisa** instalar Python, usar terminal nem rodar arquivos `.bat`.

### 1. Instale no computador (Windows 10 ou 11)
1. Baixe o **`CompanionSetup.exe`** clicando em [**Baixar Instalador (Windows)**](https://github.com/fispo/notify.me/releases/latest).
2. Abra o arquivo e siga os passos do instalador (em português).
   - *Você pode marcar a opção para criar um atalho na Área de Trabalho e iniciar junto com o Windows.*
3. > **Aviso do Windows (SmartScreen)?** Como o Companion é um projeto gratuito de código aberto (sem certificado pago), o Windows pode mostrar *"O Windows protegeu seu computador"*. Clique em **Mais informações → Executar assim mesmo**.

### 2. Prepare o celular Android *(apenas na primeira vez)*
Para que o cabo USB permita a conversa local entre o celular e o PC, ative a **Depuração USB** no aparelho:

- **Android padrão / Motorola:** *Configurações → Sobre o telefone → toque 7 vezes em "Número da versão" → volte em Sistema → Opções do desenvolvedor → ative "Depuração USB"*.
- **Samsung:** *Configurações → Sobre o telefone → Informações do software → toque 7 vezes em "Número de compilação" → volte em Configurações → Opções do desenvolvedor → ative "Depuração USB"*.
- **Xiaomi / Redmi / POCO:** *Configurações → Sobre o telefone → toque 7 vezes em "Versão do MIUI/HyperOS" → Configurações adicionais → Opções do desenvolvedor → ative "Depuração USB"*.

*(Essa opção é usada apenas para autorizar a conexão local pelo próprio cabo USB — seus dados não vão para a internet.)*

### 3. Conecte pelo cabo USB
1. Ligue o celular ao computador usando um **cabo USB de dados** (alguns cabos baratos servem apenas para carregar).
2. Se aparecer **"Permitir depuração USB?"** na tela do celular, marque *"Sempre permitir deste computador"* e toque em **Permitir**.
3. No computador, clique com o **botão direito** no ícone do **Companion** perto do relógio do Windows (bandeja do sistema) e escolha **Conectar celular (USB)**.

### 4. Instale como app no celular
Na primeira abertura pelo Chrome do celular, toque na barra **"Instalar app"** no topo da tela. Um ícone **Companion** vai aparecer na sua tela inicial para abrir sempre em tela cheia.

> **Guia inicial:** Na primeira abertura, o app exibe um **Guia inicial** interativo explicando os principais recursos. Você pode reabri-lo quando quiser pelo link **"Ver guia inicial"** no rodapé da tela.

---

## Dúvidas frequentes

- **Precisa de internet para funcionar?**
  Não. Toda a comunicação acontece diretamente pelo cabo USB entre o seu PC e o seu celular.
- **Meus dados ou notificações vão para algum servidor na nuvem?**
  Não. Não há login, conta, anúncios nem telemetria. Tudo fica apenas no seu computador e no seu celular.
- **A capa da música não apareceu no relógio — é erro?**
  Não. Alguns aplicativos não enviam a capa para o controle de mídia do Windows. Com Spotify, YouTube no Chrome/Edge e players compatíveis a capa aparece automaticamente; sem capa, o relógio continua funcionando com o fundo padrão.
- **Meu celular não foi reconhecido pelo PC.**
  Confira se o cabo USB transfere dados, se a **Depuração USB** está ligada e se você tocou em **Permitir** no aviso do celular. Depois clique novamente em **Conectar celular (USB)** na bandeja do Windows.

---

## Área Técnica (para desenvolvedores)

<details>
<summary><strong>🏗 Arquitetura e estrutura do projeto</strong></summary>

```
Notificações do Windows (wpndatabase.db)      ─┐
Tema, Accent & Wallpaper (Win32 / Registro)    ├─► Companion (Rust + Bandeja do Sistema)
Mídias (WinRT GSMTC) + Volume (Core Audio)     │        │  USB — adb reverse tcp:8100 tcp:8100
Stats (RAM/Bateria/Uptime) & Ações (Win32)     │        ▼
Programas do PC (Shell COM / config.json)     ─┘   App PWA no celular (SSE ao vivo)
```

| Caminho | Função |
|---|---|
| `src/main.rs` | Entrada GUI/CLI (`serve [--open] [--autostart] [--no-tray]` e `connect`), instância única e bandeja do sistema |
| `src/theme.rs` | Detecção nativa de tema claro/escuro, Accent Color e papel de parede da área de trabalho |
| `src/system.rs` | Estatísticas nativas Win32 (`GlobalMemoryStatusEx`, `GetSystemPowerStatus`, `GetTickCount64`) e ações allowlisted (`lock`, `screen_off`) |
| `src/tray.rs` | Ícone nativo na bandeja do Windows, menu de contexto, balões e autostart |
| `src/notifications.rs` | Leitura somente-leitura de `wpndatabase.db` e parse XML seguro (`quick-xml`) |
| `src/media.rs` | WinRT GSMTC + Core Audio (com fallback via `SendInput`) |
| `src/launcher.rs` | Descoberta nativa Shell COM, favoritos e allowlist |
| `src/adb.rs` | Conexão USB via `adb reverse` (CLI, bandeja e API) |
| `src/security.rs` | Guard `Host`/CSRF, rate limiting (10 req / 10s), CSP, bloqueio UNC/extensão e anti-SSRF com *DNS pinning* |
| `src/server.rs` | Servidor Axum HTTP/SSE com assets `static/` embutidos no binário |
| `static/` | Interface PWA (`index.html`, `style.css`, `app.js`, `sw.js`, `manifest.webmanifest`, `icons/`) |
| `installer/Companion.iss` | Script Inno Setup 6 para `CompanionSetup.exe` |
| `installer/build-installer.ps1` | Compila o projeto e empacota o instalador localmente |
| `docs/` | Landing page do projeto (GitHub Pages) + assets de mídia |
| `.github/workflows/` | Pipelines de Release (`release.yml`) e Pages (`pages.yml`) compatíveis com SHA-256 |
| `tests/api_tests.rs` | Testes unitários e de integração |

</details>

<details>
<summary><strong>⚙ Compilar o instalador a partir do GitHub</strong></summary>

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

Saída gerada: `dist\CompanionSetup.exe` e `dist\SHA256SUMS.txt`.

### Opção B — Automático via GitHub Actions
- **`.github/workflows/release.yml`**: ao enviar uma tag `v*` (ex.: `git tag v2.1.0 && git push origin v2.1.0`), roda `cargo test`, compila `--release`, baixa o `adb`, empacota `CompanionSetup.exe` + `SHA256SUMS.txt` e publica a Release.
- **`.github/workflows/pages.yml`**: publica `docs/` automaticamente no GitHub Pages em pushes para `main`.

</details>

<details>
<summary><strong>🔧 Configuração avançada (config.json)</strong></summary>

Quando executado a partir do código-fonte, usa `config.json` na raiz. Quando instalado via `CompanionSetup.exe`, salva em `%APPDATA%\Companion\config.json`.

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

</details>

<details>
<summary><strong>🌐 Endpoints HTTP / SSE</strong></summary>

| Rota | Descrição |
|---|---|
| `GET /` | Interface web / PWA |
| `GET /api/theme` | Tema atual do Windows (`mode`, `accent`, `has_wallpaper`, `wallpaper_url`) |
| `GET /api/theme/wallpaper` | Plano de parede atual da área de trabalho |
| `GET /api/system/stats` | Uso de RAM, bateria (se disponível) e uptime do PC |
| `POST /api/system/action` | `{ action: "lock"\|"screen_off" }` — ações nativas allowlisted (rate-limited) |
| `GET /api/notifications` | Lista atual de notificações |
| `GET /api/image?key=<id>&kind=preview\|icon` | Imagens das notificações |
| `GET /api/media` | Sessões de mídia ativas e volume |
| `GET /api/media/thumb?id=<id>` | Capa da faixa |
| `POST /api/media/control` | `{ id?, action: "play_pause"\|"play"\|"pause"\|"next"\|"previous" }` |
| `POST /api/media/volume` | `{ action: "set"\|"step"\|"toggle_mute", level?, delta?, pid? }` |
| `GET /api/programs?q=&refresh=0\|1` | Lista de programas (`pinned`, `all`, `total`) |
| `POST /api/programs/launch` | `{ id }` — abre programa da allowlist (rate-limited) |
| `POST /api/programs/pin` | `{ id, pinned }` — fixa/desafixa favorito |
| `POST /api/adb/connect` | Aciona conexão USB via `adb reverse` (rate-limited) |
| `GET /api/stream` | SSE com eventos `theme`, `snapshot` e `media` |
| `GET /api/health` | Diagnóstico completo |

</details>

<details>
<summary><strong>🛡 Segurança e testes</strong></summary>

- Servidor escuta apenas em `127.0.0.1` (tráfego do celular via túnel USB `adb reverse`).
- Validação de `Host` (anti-DNS rebinding) e `Origin`/`Sec-Fetch-Site` (anti-CSRF) em todas as rotas.
- Rate limiter (janela deslizante de 10 req / 10s → `429`) aplicado após Host/CSRF em `/api/programs/launch`, `/api/system/action` e `/api/adb/connect`.
- Anti-SSRF com *DNS pinning*, allowlist de MIME raster e validação de *magic bytes* (SVG bloqueado).
- Frontend sem `innerHTML`, sem scripts inline e compatível com `Content-Security-Policy` restrita.
- Ações de sistema (`lock`, `screen_off`) via API Win32 direta com `#[serde(deny_unknown_fields)]`, sem shell.

```powershell
cargo test
```

</details>
