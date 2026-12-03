# pad360

Daemon Linux que transforma controles genéricos (DirectInput/HID: adaptadores PS1/PS2, DragonRise, "USB Gamepad" etc.) em um Xbox 360 virtual via `uinput`, repassando o rumble. Jogos, Proton/Wine e SDL passam a ver um pad XInput padrão.

Nasceu do protótipo `pad-xbox` do repo omarchy-env (só o 0810:0001, mapeamento fixo).

## Plano

1. **Descoberta**: todo dispositivo evdev com cara de joystick (eixos + botões `BTN_JOYSTICK`/`BTN_GAMEPAD`) que **não** tenha driver dedicado (xpad, hid-sony, hid-nintendo, hid-playstation…). Um pad virtual por pad real; hotplug.
2. **Mapeamento automático**: `gamecontrollerdb.txt` da comunidade SDL (empacotado, licença zlib). GUID calculado como o SDL faz (bus/vendor/product/version) e índices `bN`/`aN`/`hN` na ordem do SDL no Linux. Override do usuário em `/etc/pad360/mappings.txt` no mesmo formato. Sem mapeamento: layout padrão por ordem dos botões + `pad360 learn` (pergunta botão a botão e grava a linha SDL).
3. **Dois modos de saída** (`/etc/pad360/config.toml`, `mode = "xinput" | "dinput"`):
   - **xinput** (padrão): Xbox 360 com fio (`045e:028e`, nome e capacidades do `xpad`). Jogos modernos, Proton/XInput, SDL. No DirectInput o Wine junta LT/RT num eixo Z, como o Windows.
   - **dinput**: joystick genérico (códigos `BTN_TRIGGER…`, ID próprio, fora do banco do SDL), L2/R2 como botões, mesma ordem para qualquer pad. Para jogos antigos que só leem DirectInput (ex.: NFSU: com o modo xinput o nitro no L2 e o L1/R1 deixam de ser aceitos).
   - Trocar em tempo de execução: `pad360 mode xinput|dinput` (recria o pad virtual).
4. **Esconder o pad cru** em tempo de execução: `EVIOCGRAB` + `chmod 0600`/limpar ACL do `event*`/`js*` daquele pad (sem regra udev por modelo; o nó volta ao normal ao reconectar).
5. **Rumble** nos dois modos: repasse de `FF_RUMBLE` (e periodic) com mapa de ids; pads de 1 motor recebem o maior dos dois.
6. **Entrega**: serviço systemd de sistema + PKGBUILD (AUR).

## O que já se sabe (protótipo `pad-xbox`, Proton Experimental)

- Como Xbox 360 (e também como pad genérico reconhecido pelo SDL), o DirectInput do Wine mostra 10 botões, L1/R1 = botões 4/5, L2/R2 no mesmo eixo Z, sem force feedback.
- O pad cru `0810:0001` (sem daemon) funcionava no NFSU com L2 como botão.

## Stack

- Rust (stable, via mise) + crate `evdev` (uinput e force feedback).
- Testes: `cargo test` para GUID, parser do db e tradução de eventos (sem hardware).
- Deploy: binário único + serviço systemd (root) + PKGBUILD (AUR).
