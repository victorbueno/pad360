<p align="center"><img src="assets/banner.png" alt="pad360: qualquer controle genérico vira um Xbox 360 no Linux" width="100%"></p>
<p align="center">
  <a href="https://github.com/victorbueno/pad360/actions/workflows/ci.yml"><img src="https://github.com/victorbueno/pad360/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/victorbueno/pad360/actions/workflows/ci.yml"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fvictorbueno%2Fpad360%2Fbadges%2Fcoverage.json" alt="coverage"></a>
  <a href="https://github.com/victorbueno/pad360/releases/latest"><img src="https://img.shields.io/github/v/release/victorbueno/pad360" alt="latest release"></a>
  <a href="https://github.com/victorbueno/pad360/commits/main"><img src="https://img.shields.io/github/last-commit/victorbueno/pad360" alt="last commit"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/victorbueno/pad360" alt="license MIT"></a>
</p>

# pad360: use qualquer controle genérico como Xbox 360 no Linux

**O pad360 é um pequeno daemon Linux que transforma controles genéricos DirectInput/HID (controles de PS1/PS2 em adaptador USB, DragonRise, "USB Gamepad", Twin USB e pads sem marca parecidos) em um controle Xbox 360 virtual, com vibração (force feedback) funcionando.** Steam, Proton, Wine, SDL e jogos nativos passam a ver um pad XInput padrão, com o layout de botões certo e sem configurar jogo por jogo.

> 🇬🇧 [Read in English](README.md)

## O problema que ele resolve

- **Controle não detectado no Steam, Proton ou Wine.** Adaptadores USB baratos aparecem como um joystick cru, com layout errado ou desconhecido.
- **Botões trocados** (L1/R1 e L2/R2 nos lugares errados, Cross/Circle invertidos, D-pad virando eixo).
- **Gatilhos (L2/R2) sem funcionar** ou presos em um único eixo.
- **Sem vibração** em controles de PS1/PS2 por adaptador USB.
- **Cada jogo pede o próprio mapeamento.** O pad360 mapeia o controle uma vez, no nível do sistema.

## Instalação

Primeiro, pegue uma vez a versão da [última release](https://github.com/victorbueno/pad360/releases/latest) (os comandos abaixo usam `$V`):

```bash
V=$(curl -fsSL https://api.github.com/repos/victorbueno/pad360/releases/latest | sed -n 's/.*"tag_name": "v\(.*\)".*/\1/p'); echo "$V"
```

Depois escolha a sua distro. Todos os pacotes são estáticos, para x86_64 ou aarch64 (ARM), e não têm dependências.

### Arch Linux, Omarchy, Manjaro, EndeavourOS

```bash
git clone https://github.com/victorbueno/pad360 && cd pad360
makepkg -si          # compila do código-fonte com cargo
sudo systemctl enable --now pad360
```

Um pacote no AUR (`pad360-bin`) está planejado.

### Debian, Ubuntu, Linux Mint, Pop!_OS, Raspberry Pi OS

```bash
A=$(dpkg --print-architecture)   # amd64 ou arm64
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360_${V}_$A.deb
sudo apt install ./pad360_${V}_$A.deb
sudo systemctl enable --now pad360
```

### Fedora, RHEL, Rocky, AlmaLinux

```bash
A=$(uname -m)                    # x86_64 ou aarch64
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-1.$A.rpm
sudo dnf install ./pad360-$V-1.$A.rpm
sudo systemctl enable --now pad360
```

### openSUSE

```bash
A=$(uname -m)
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-1.$A.rpm
sudo zypper --no-gpg-checks install ./pad360-$V-1.$A.rpm
sudo systemctl enable --now pad360
```

### Qualquer outra distro (NixOS, Gentoo, Void, Alpine...)

```bash
A=$(uname -m)
curl -LO https://github.com/victorbueno/pad360/releases/download/v$V/pad360-$V-linux-$A.tar.gz
tar xzf pad360-$V-linux-$A.tar.gz && cd pad360-$V-linux-$A
sudo make install
sudo systemctl enable --now pad360
```

Sem systemd (Alpine, Void, Artix): rode `sudo pad360 daemon` pelo seu init (OpenRC, runit, s6). O módulo `uinput` precisa estar carregado: `sudo modprobe uinput`.

### Compilar do código-fonte (qualquer distro)

```bash
git clone https://github.com/victorbueno/pad360 && cd pad360
sudo make install                 # precisa de Rust (cargo)
sudo systemctl enable --now pad360
```

### Conferir que funciona

```bash
pad360 doctor    # confere uinput, o daemon e os pads; diz como corrigir cada falha
```

Plugue o controle e jogue. Os checksums de cada arquivo da release estão em `SHA256SUMS`. Requisitos: Linux com o módulo `uinput` (todo kernel comum).

## Como funciona (convenções, sem configurar)

| Convenção | O que o pad360 faz por padrão |
|---|---|
| **Quais controles** | Todo dispositivo evdev com cara de joystick **sem driver dedicado no kernel**. Controles Xbox, DualShock/DualSense e Switch ficam de fora de propósito. |
| **Mapeamento** | Buscado no [SDL GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) da comunidade (embutido), com o mesmo GUID que o SDL calcula. Controle desconhecido recebe um layout padrão. |
| **Modo** | `xinput`: um Xbox 360 com fio virtual (`045e:028e`). |
| **Controle cru** | Escondido enquanto o pad360 o controla, para os jogos não verem dois controles. |
| **Vibração** | Repassada ao controle real; controles de um motor recebem o maior dos dois motores. |
| **Hotplug** | Plugue e desplugue quando quiser. Um pad virtual por pad real. |
| **Arquivo de config** | Nenhum é necessário. Opcional: `/etc/pad360/config.toml`. |

### Modos

Troque em tempo de execução, sem reiniciar: `pad360 mode xinput|dinput|off`.

| Modo | Para quê |
|---|---|
| `xinput` (padrão) | Jogos modernos, Steam, Proton, SDL. |
| `dinput` | Jogos antigos que só leem DirectInput e precisam de L2/R2 como botões. |
| `off` | Controle cru, como se o pad360 não existisse. Para jogos com mods próprios de controle. |

### Comandos

```text
pad360 list              pads detectados, GUID e qual mapeamento foi usado
pad360 doctor            confere uinput, o daemon e os pads; mostra a correção de cada falha
pad360 learn [id]        ensina ao pad360 um controle desconhecido ou mapeado errado (aperte cada botão quando pedido)
pad360 mode [modo]       mostra ou troca o modo
pad360 rumble [reset]    contadores de vibração por pad (updates e plays recebidos x enviados)
pad360 debug on|off      loga cada efeito de force feedback
pad360 --version
```

### Config opcional: `/etc/pad360/config.toml`

```toml
mode = "xinput"        # xinput | dinput | off
merge_motors = true    # controles de um motor: strong = weak = max(strong, weak)
ignore = ["0810:0001"] # vendor:product (hex) de pads que o pad360 não deve tocar
```

Suas próprias linhas de mapeamento SDL ficam em `/etc/pad360/mappings.txt` (mesmo formato do `gamecontrollerdb.txt`) e vencem o banco embutido.

## Perguntas frequentes

**O pad360 funciona com controles de PS1/PS2 em adaptador USB?**

Sim, esse é o alvo principal (por exemplo `0810:0001`, "Twin USB Gamepad", "Dual PSX Adaptor"), inclusive a vibração.

**Funciona com Steam e Proton?**

Sim. O Steam vê um Xbox 360 de verdade. Se você também ativou o Steam Input para controles genéricos, desative-o para o controle cru e evite duplicar.

**É seguro? Por que roda como root?**

Criar dispositivos virtuais (`/dev/uinput`) e esconder o controle cru exige root. O socket de controle `/run/pad360.sock` é `root:input` com permissão `0660`.

**Funciona em Wayland / Hyprland / X11?**

Sim. Ele atua abaixo do servidor gráfico, em evdev e uinput.

**Funciona com controles Bluetooth?**

Qualquer controle que apareça como joystick evdev sem driver dedicado funciona. Os que têm driver (DualShock, DualSense, Xbox, Switch Pro) já funcionam nativamente e são ignorados.

**Qual a diferença para xboxdrv, antimicrox ou Steam Input?**

O xboxdrv não é mais mantido e exige configuração manual por controle. O antimicrox e o Steam Input remapeiam dentro de um único aplicativo. O pad360 atua no sistema todo, é automático (usa o banco SDL) e repassa a vibração.

## Ensine o seu controle ao pad360 (`pad360 learn`)

Se o seu controle não está no banco, ou os botões saem trocados, grave o mapeamento você mesmo. Leva cerca de um minuto e não precisa de root:

```bash
pad360 learn            # ou: pad360 learn 0810:0001 quando há vários controles plugados
```

O pad360 pede cada controle em sequência (A, B, X, Y, ombros, gatilhos, Back, Start, cliques dos analógicos, D-pad e os dois analógicos). Aperte o controle pedido, ou Enter para pular. No fim ele salva o mapeamento, aplica e deixa tudo como estava. Rode `pad360 list` para ver o `mapping=...` do controle. O mapeamento também é impresso para você compartilhar: abra uma [issue de mapeamento](https://github.com/victorbueno/pad360/issues/new?template=mapping.yml) com ele e todo mundo com o mesmo controle passa a ter.

## Solução de problemas

| Sintoma | Causa e correção |
|---|---|
| `pad360 doctor` diz que o daemon não responde | `sudo systemctl enable --now pad360`. Se já está rodando, entre no grupo `input`: `sudo usermod -aG input $USER`, depois saia e entre na sessão. |
| `/dev/uinput` não existe | `sudo modprobe uinput`. O serviço roda isso a cada inicialização. |
| Controle não aparece na lista | Ele tem driver nativo (Xbox, DualShock, DualSense, Switch), está em `ignore` ou não é um joystick evdev. Veja `pad360 list` e `dmesg`. |
| O jogo ainda vê dois controles | O pad está em `mode = "off"` ou o Steam Input também o remapeia. Rode `pad360 mode xinput`. |
| L2/R2 viram um único eixo em jogo DirectInput | Comportamento do Wine/Windows para pads Xbox. Use `pad360 mode dinput` nesse jogo. |
| Botões trocados, ou controle desconhecido | Rode `pad360 learn` e aperte cada controle quando pedido. Ele grava o mapeamento certo para você. |
| Vibração fraca ou travando | Adaptadores PlayStation têm um motor quase liga/desliga. `pad360 rumble` mostra o tráfego; `merge_motors = true` (padrão) põe toda a força no motor forte. |
| Pad continua escondido após `systemctl stop pad360` | Replugue o controle, ou use `pad360 mode off` antes de parar. |

## Status e roadmap

- [x] Descoberta, mapeamento SDL, modos `xinput`/`dinput`/`off`, vibração com redução de tráfego, hotplug, `doctor`.
- [x] `pad360 learn`: mapear um controle desconhecido botão a botão e gravar a linha SDL.
- [ ] Pacote no AUR e PID USB próprio para o modo `dinput` (hoje `1209:0001`, um PID de teste).

## Desenvolvimento

```bash
cargo test              # testes unitários e de CLI, sem hardware nem root
cargo llvm-cov --summary-only   # cobertura (precisa do cargo-llvm-cov)
PAD360_NO_HIDE=1 PAD360_SOCKET=$XDG_RUNTIME_DIR/pad360.sock PAD360_CONFIG=/tmp/c.toml pad360 daemon   # sem root
```

O badge de cobertura conta o que roda sem hardware. Os trechos que falam com um controle de verdade (tradução do force feedback, criação do dispositivo `uinput`, esconder o nó cru) precisam de um aparelho físico, então são verificados à mão em pads reais e não pela CI.

## Como contribuir

Todo mundo pode ajudar, e a maior parte não exige Rust. Os detalhes estão no [CONTRIBUTING.md](CONTRIBUTING.md) (em inglês).

| Você tem... | Faça isto |
|---|---|
| Um controle que funciona | Abra um [pad report](https://github.com/victorbueno/pad360/issues/new?template=pad-report.yml) para ele entrar na lista de suportados. |
| Um controle com botões trocados ou faltando | Rode `pad360 learn`, depois abra uma [issue de mapeamento](https://github.com/victorbueno/pad360/issues/new?template=mapping.yml) com a linha que ele imprime, ou mande-a em um PR para `data/overrides.txt`. |
| Um bug | Abra um [bug report](https://github.com/victorbueno/pad360/issues/new?template=bug.yml) com a saída de `pad360 doctor`. |
| Uma distro que não cobrimos | Empacote (AUR, Nix, Alpine, Gentoo, Void, COPR, PPA...) e avise. |
| Outro init | Adicione um serviço OpenRC, runit ou s6 em `dist/`. |
| Outro hardware (Bluetooth, placas ARM) | Teste e conte o que aconteceu, para o bem ou para o mal. |
| Outro idioma | Traduza o README como `README.<idioma>.md`. |
| Conhecimento de Rust | Pegue uma `good first issue`, ou o `pad360 learn` do roadmap. |
| Uma estrela ou um compartilhamento | Ajuda quem tem o mesmo adaptador a achar o projeto. |

## Licença

MIT. O `gamecontrollerdb.txt` embutido vem do [SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) (licença zlib).
