# Seguridad

## Modelo de amenazas

- `rog-g614d` corre como root y escucha en `/run/rog-g614d.sock` (modo `0660`, grupo `socket_group`, por defecto `wheel`).
- Quien está en ese grupo puede mandar al daemon bytes arbitrarios. Es la frontera de confianza: el control de acceso es tan grueso como el grupo.
- Con acceso al socket se puede: cambiar perfil, límite de carga, atributos de `asus-armoury` (PPT, TGP, MUX), curvas de ventilador e iluminación. No hay comandos de shell, de archivos ni de red.
- El daemon registra en el journal una línea por petición con uid, pid (de `SO_PEERCRED`) y comando.
- No se defiende de root ni de quien edite `/etc/rog-g614/config.toml` o el estado guardado: ambos son de root.

## Qué valida el daemon

- Línea de petición: máximo 4 KiB, plazo total de 2 s para recibirla, UTF-8 válido y terminada en salto de línea (una línea incompleta no se ejecuta).
- Gramática estricta: comando desconocido, opcional mal escrito o argumento sobrante dan `ERR`.
- Nombres de `asus-armoury`: solo `[A-Za-z0-9_]`, para que `../` no escape del directorio; el valor se comprueba contra `min_value`, `max_value` y `possible_values` del kernel.
- Rangos: límite de carga 40..=100, brillo 0..=3, colores `RRGGBB`.
- Curvas de ventilador: 8 puntos, 20..=110 °C crecientes, 0..=100 %.
- Hardware: el daemon solo abre los hidraw/evdev de N-KEY ASUS conocidos.

## Acciones de shell

`m4_action` y `m5_action` pueden ser un comando que se ejecuta con `sh -c` como root. Salen solo de la configuración de root; ningún comando del socket puede fijarlas ni cambiarlas. Con el servicio endurecido (`dist/rog-g614d.service`, `nix/module.nix`) corren dentro de su sandbox: sin escritura fuera de `/var/lib/rog-g614` y `/run`, `$HOME` en solo lectura, sin sockets de red.

## Endurecimiento de systemd

`NoNewPrivileges`, `ProtectSystem=strict`, `ProtectHome=read-only`, `PrivateTmp`, `RestrictAddressFamilies=AF_UNIX AF_NETLINK`, `SystemCallFilter=@system-service`, `MemoryDenyWriteExecute` y otros. No se activan `ProtectKernelTunables`, `PrivateDevices` ni `DevicePolicy=closed` porque el daemon escribe en `/sys` y en `/dev` (hidraw, uinput, input).

## Cómo reportar un fallo

Abre un aviso de seguridad privado en GitHub (pestaña *Security* > *Report a vulnerability* del repositorio). No publiques detalles en un issue abierto hasta que haya corrección.
