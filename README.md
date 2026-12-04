# pad360

Daemon Linux que transforma controles genéricos (DirectInput/HID: adaptadores PS1/PS2, DragonRise, "USB Gamepad" etc.) em um Xbox 360 virtual via `uinput`, repassando o rumble. Jogos, Proton/Wine e SDL passam a ver um pad XInput padrão.

Nasceu do protótipo `pad-xbox` do repo omarchy-env (só o 0810:0001, mapeamento fixo).

## Plano

1. **Descoberta**: todo dispositivo evdev com cara de joystick (eixos + botões `BTN_JOYSTICK`/`BTN_GAMEPAD`) que **não** tenha driver dedicado (xpad, hid-sony, hid-nintendo, hid-playstation…). Um pad virtual por pad real; hotplug.
2. **Mapeamento automático**: `gamecontrollerdb.txt` da comunidade SDL (empacotado, licença zlib). GUID calculado como o SDL faz (bus/vendor/product/version) e índices `bN`/`aN`/`hN` na ordem do SDL no Linux. Override do usuário em `/etc/pad360/mappings.txt` no mesmo formato. Sem mapeamento: layout padrão por ordem dos botões + `pad360 learn` (pergunta botão a botão e grava a linha SDL).
3. **Três modos** (`/etc/pad360/config.toml`, `mode = "xinput" | "dinput" | "off"`):
   - **xinput** (padrão): Xbox 360 com fio (`045e:028e`, nome e capacidades do `xpad`). Jogos modernos, Proton/XInput, SDL. No DirectInput o Wine junta LT/RT num eixo Z, como o Windows.
   - **dinput**: joystick genérico (códigos `BTN_TRIGGER…`, ID próprio, fora do banco do SDL), L2/R2 como botões, mesma ordem para qualquer pad. Para jogos antigos que só leem DirectInput (ex.: NFSU: com o modo xinput o nitro no L2 e o L1/R1 deixam de ser aceitos).
   - **off**: pad cru, como se o pad360 não existisse. O daemon destrói o virtual, solta o `EVIOCGRAB`, fecha o fd e roda `udevadm trigger --action=change --settle` no dispositivo para o udev reaplicar grupo `input` 0660 + ACL `uaccess`. Continua detectando hotplug (aparece em `pad360 list`) e volta a xinput/dinput sem reiniciar. Para jogos com mods próprios de controle, ex.: NFSU com NFSU.XInput + NFSU.Vibration, cujo rumble usa ConstantForce, que o pad virtual dinput não oferece.
   - Trocar em tempo de execução: `pad360 mode xinput|dinput|off` (recria/destrói o pad virtual).
4. **Esconder o pad cru** em tempo de execução: `EVIOCGRAB` + `chmod 0600`/limpar ACL do `event*`/`js*` daquele pad (sem regra udev por modelo; o nó volta ao normal ao reconectar).
5. **Rumble** nos dois modos: repasse de `FF_RUMBLE` (e periodic) com mapa de ids; pads de 1 motor recebem o maior dos dois.
6. **Rumble** (`rumble = "adaptive" | "direct"`, padrão `adaptive`; `levels = [35, 50, 65, 80, 100]` = velocidade do motor em % dos níveis 1..5, o 1 é o mínimo em que o motor gira):
   - **direct**: repassa a magnitude como veio (só `merge_motors`/conversão de ConstantForce).
   - **adaptive** (`src/rumble.rs`): jogos como o NFSU mandam milhares de uploads numa faixa estreita (30–49%), e o motor parece sempre igual. Cada pad mantém um histograma (64 faixas) de `max(strong, weak)` dos uploads FF_RUMBLE (zero é ignorado; as contagens caem pela metade a cada 2000 amostras e tudo zera após 120 s sem upload). Com menos de 50 amostras repassa como veio; depois os percentis 20/40/60/80 definem os 5 níveis (cada um usado ~20% das vezes) e cada nível vira `levels[n]`. Efeitos curtos (`replay.length` < 200 ms) sobem um nível; a classe de duração (curto <200, médio <600, longo <2000, contínuo) fica só no status.
   - `pad360 rumble` mostra por pad o modo, nº de amostras, limiares atuais e a tabela nível × duração; `pad360 rumble reset` zera. `pad360 debug on` loga também nível e classe.
6. **Entrega**: serviço systemd de sistema + PKGBUILD (AUR).

## O que já se sabe (protótipo `pad-xbox`, Proton Experimental)

- Como Xbox 360 (e também como pad genérico reconhecido pelo SDL), o DirectInput do Wine mostra 10 botões, L1/R1 = botões 4/5, L2/R2 no mesmo eixo Z, sem force feedback.
- O pad cru `0810:0001` (sem daemon) funcionava no NFSU com L2 como botão.

## Stack

- Rust (stable, via mise) + crate `evdev` (uinput e force feedback).
- Testes: `cargo test` para GUID, parser do db e tradução de eventos (sem hardware).
- Deploy: binário único + serviço systemd (root) + PKGBUILD (AUR).

## Fatia 1 (implementada)

- `pad360 daemon | list | mode [xinput|dinput|off]`; unit systemd em `dist/pad360.service`. Config em `/etc/pad360/config.toml` (`mode`, `merge_motors` — padrão true: todo rumble no motor forte, o fraco desligado —, `ignore`), mapeamentos do usuário em `/etc/pad360/mappings.txt`, socket `/run/pad360.sock` (root:input 0660).
- `data/gamecontrollerdb.txt`: cópia de https://github.com/mdqinc/SDL_GameControllerDB (`gamecontrollerdb.txt`, branch master) baixada em 2026-12-03, licença zlib (Copyright SDL_GameControllerDB contributors). `data/overrides.txt` vence o db: o db tem L1/R1 e L2/R2 trocados para o `0810:0001` v0110 (verificado em hardware).
- Para testar sem root: `PAD360_NO_HIDE=1 PAD360_SOCKET=$XDG_RUNTIME_DIR/pad360.sock PAD360_CONFIG=/tmp/c.toml pad360 daemon` (`PAD360_ALLOW_VIRTUAL=1` aceita pads criados via uinput).
- Parar o daemon não restaura permissões do nó escondido; ele volta ao normal ao reconectar o pad.
