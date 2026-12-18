# Hallazgos de la prueba de reposo

## Estado de la integración

`doghotd` acepta `DOGHOT_REST_LIGHT_AFTER` y `DOGHOT_REST_DEEP_AFTER` al
cargar la configuración (`crates/doghotd/src/service/settings.rs`). Sin embargo,
`rest_runtime::start` instancia `RestConfig::default()` y no recibe esos valores.
Además, `/status` devuelve solo salud de Xvnc, Chromium, CDP y el perfil; no
publica el estado de reposo. La prueba it-9 registra estos límites, mide PSS
activo y ligero y simula el reposo profundo pausando el árbol Chromium, sin
modificar el servicio.

El resultado de cada ejecución, incluidas las mediciones disponibles y el
tiempo de despertar MCP, se guarda en `bench-rest-out.json`; el log de servicio
es `doghot-rest.log`.
