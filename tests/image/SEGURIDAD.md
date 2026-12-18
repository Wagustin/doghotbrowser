# Seguridad de Chromium en la imagen

El workflow `Runtime image test` compara estas combinaciones en Ubuntu 24.04,
sin cambiar sysctls. `OK` significa que `/healthz` respondió 200 y Chromium
permaneció vivo. Los valores medidos para el commit se publican en el artefacto
`image-test-results/security-results.json` junto con los logs.

| Seccomp | AppArmor confinado | AppArmor unconfined |
| --- | --- | --- |
| Docker por defecto | Falla | Falla |
| Perfil Doghot derivado del predeterminado | Falla | Falla: Chromium sin sandbox usable |
| unconfined | **OK** | Falla |

La combinación menos permisiva observada es `seccomp=unconfined` con AppArmor
confinado. La ejecución `50392161794` pasó. `/healthz` respondió en 1.02 s;
MCP listó 11 herramientas; `view_ok` fue `true`; Chromium y Xvnc estaban vivos;
no hubo procesos root ni flag `--no-sandbox`; y el reinicio fue correcto.
La memoria fue 192.8 MiB en reposo y 191.9 MiB tras navegar; la imagen midió
966045273 bytes. El artefacto `image-test-results` contiene JSON y logs.

El perfil personalizado parte del perfil predeterminado publicado por Moby.
Añade `clone` para clones normales y para `CLONE_NEWUSER`, y autoriza
`clone3`, `unshare` y `setns`. Seccomp no puede inspeccionar de forma segura la
estructura apuntada por el argumento de `clone3`, por lo que esa syscall se
autoriza sin filtrar flags. En la ejecución citada, ninguna combinación con
el perfil custom arrancó Chromium; los logs están en el artefacto.
