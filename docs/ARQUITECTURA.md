# Arquitectura de doghotbrowser

doghotbrowser mantiene una computadora Chromium visible para un agente. El
contenedor guarda el perfil del navegador en `/data/profile` y el estado en
`/data/state`; el volumen `/data` permite conservarlos entre reinicios.

## Componentes y procesos

- `doghotd` es el daemon Rust. `doghot serve` carga `doghot.toml` (si existe),
  aplica las variables de entorno admitidas y publica HTTP en el puerto 7300.
- El daemon inicia un proceso **Xvnc** en `DISPLAY=:0`, con pantalla
  predeterminada de 1280×800 y socket RFB Unix en `/run/doghot/rfb.sock`.
- Inicia **Chromium con ventana** sobre esa pantalla, usa
  `/data/profile` y restablece la última sesión. Si Chromium termina, lo
  reinicia con espera creciente; tras cinco salidas en diez minutos notifica
  si hay un notificador configurado.
- Chromium habla con el daemon mediante **CDP por pipes**, no por puerto TCP.
  El supervisor instala una lista permitida de métodos; no se habilita
  `Runtime.enable`.
- `doghot-human` genera trayectorias de ratón, planes de tecleo y ráfagas de
  scroll deterministas a partir de una semilla. `doghot-x11` envía eventos
  mediante XTest y captura la pantalla mediante XShm.
- El visor estático en `/` incluye noVNC y una barra lateral de estado, reposo,
  propuestas y toma de control. El daemon hace proxy de RFB sobre WebSocket.

En el contenedor se ejecutan doghotd, Xvnc y Chromium (con sus procesos hijos).
No se usa gestor de ventanas. La imagen ejecuta el daemon como UID 10001, crea
`/data/profile` y `/data/state`, y expone 7300.

## Protocolos y rutas HTTP

| Ruta | Uso |
|---|---|
| `POST /mcp` | MCP sobre HTTP; requiere token de agente en `Authorization: Bearer …`. |
| `GET /vnc` | Proxy RFB/WebSocket; requiere token humano. |
| `POST /control` | Solicita el control humano; responde conflicto si ya hay controlador. |
| `GET /` y recursos estáticos | Visor y noVNC. |
| `GET /status`, `GET /healthz` | Estado y comprobación de Xvnc, Chromium, CDP y perfil escribible. |

El socket RFB es Unix; no se publica un puerto VNC. El agente controla la
pantalla mediante MCP y las acciones XTest; la persona ve y controla el
escritorio completo mediante noVNC. La entrada RFB física reciente bloquea
acciones MCP durante diez segundos. Solo hay un controlador humano a la vez.

## Herramientas del agente

La lista MCP tiene exactamente once nombres:
`view`, `move`, `click`, `drag`, `scroll`, `type`, `key`, `wait`, `navigate`,
`tabs` y `rest`. `view` devuelve el formato de texto de la vista; las acciones
de puntero usan objetivos de vista o coordenadas y la entrada se envía por X11.
Las definiciones anuncian parámetros opcionales descritos por el protocolo del
proyecto, pero la implementación actual no completa todas las modalidades:
`view` captura texto, `navigate` navega por CDP y `tabs` solo lista, activa o
cierra pestañas. `tabs new/pin/restore`, vista gráfica/capturas, deltas,
propuestas MCP y control funcional completo de reposo aún no están conectados.

## Reposo: diseño y estado actual

La máquina de estados contempla activo, reposo ligero y profundo. Los valores
predeterminados de configuración son cinco minutos para reposo ligero,
45 minutos para profundo, propuestas tras 30 minutos, expiración a 60 minutos,
descarte por defecto, umbral de pestaña de fondo de 300 MB durante diez minutos
y cierre restaurable sobre 700 MB. El diseño prevé congelar pestañas de fondo,
descartarlas y pausar el árbol Chromium/Xvnc con señales; una actividad MCP o
del visor debe despertar el navegador.

En el código de esta versión, el bucle de reposo recibe marcas de actividad
cero y una lista vacía de pestañas, y su adaptador CDP no-op. Por tanto, los
umbrales y la política anterior describen la arquitectura prevista, no una
gestión efectiva de pestañas en ejecución.

## Variables de entorno y límites conocidos

El daemon lee `DOGHOT_AGENT_TOKEN`, `DOGHOT_HUMAN_TOKEN`, `DOGHOT_PROFILE`,
`DOGHOT_CHROMIUM`, `DOGHOT_DISPLAY`, `DOGHOT_LISTEN` y `DOGHOT_RFB_SOCKET`.
El servidor estático acepta `DOGHOT_WEB_DIR`. La extensión nativa acepta
`DOGHOT_REST_SOCKET`. La imagen establece además `DOGHOT_SCREEN`,
`DOGHOT_HTTP_ADDR`, `DOGHOT_DATA_DIR`, `DOGHOT_PROFILE_DIR` y
`DOGHOT_STATE_DIR`; el entrypoint usa los directorios para crear el perfil y
el estado. El daemon no consume todas esas variables para configurar su
ejecución: el bind HTTP se cambia con `DOGHOT_LISTEN`.

No hay ruta `/cdp` ni `/metrics` en esta implementación. Las funciones de
reposo y algunas operaciones MCP siguen parciales. El modo visible no evita
desafíos interactivos, bloqueos por IP o políticas de los sitios; tampoco
garantiza que sesiones cerradas por el propio sitio sobrevivan al reposo.
WebGL depende de la configuración de Chromium y no se ofrece una garantía de
huella. Protege las credenciales y no publiques HTTP sin una red confiable o
un proxy TLS.
