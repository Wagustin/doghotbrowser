# Seguridad de Chromium en la imagen

El workflow `Runtime image test` compara estas combinaciones en Ubuntu 24.04,
sin cambiar sysctls. `OK` significa que `/healthz` respondió 200 y Chromium
permaneció vivo. Los valores medidos para el commit se publican en el artefacto
`image-test-results/security-results.json` junto con los logs.

| Seccomp | AppArmor confinado | AppArmor unconfined |
| --- | --- | --- |
| Docker por defecto | Falla: Chromium sin sandbox usable | Falla: Chromium sin sandbox usable |
| Perfil Doghot derivado del predeterminado | Falla: Chromium sin sandbox usable | Falla: Chromium sin sandbox usable |
| unconfined | **OK** | Falla en esta ejecución |

La combinación menos permisiva observada es `seccomp=unconfined` con AppArmor
confinado. El perfil personalizado se ha corregido para permitir `clone` con
`CLONE_NEWUSER`; la siguiente ejecución vuelve a medirlo. El JSON por ejecución
y los logs están en el artefacto `image-test-results`.

El perfil personalizado parte del perfil predeterminado publicado por Moby.
Añade `clone` con `CLONE_NEWUSER`, y `clone3`, `unshare` y `setns`. Seccomp no
puede inspeccionar de forma segura la estructura apuntada por el argumento de
`clone3`, por lo que esa syscall se autoriza sin filtrar flags. El workflow
prueba el perfil efectivo y almacena el JSON usado como artefacto.
