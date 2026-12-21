# Seguridad de Chromium en la imagen

El workflow `Runtime image test` compara estas combinaciones en Ubuntu 24.04,
sin cambiar sysctls. `OK` significa que `/healthz` respondió 200 y Chromium
permaneció vivo. Los valores medidos para el commit se publican en el artefacto
`image-test-results/security-results.json` junto con los logs de cada contenedor.

| Seccomp | AppArmor confinado | AppArmor unconfined |
| --- | --- | --- |
| Docker por defecto | Falla | Falla |
| Perfil Doghot (`docker/seccomp-doghot.json`) | **OK** | Falla |
| unconfined | **OK** | Falla |

La ejecución `50780673458` (commit `58db467`, 2026-12-21) pasó esta matriz.
Todos los fallos muestran el mismo error de Chromium: el zygote no puede crear
los namespaces del sandbox (`No usable sandbox!`) y el handshake CDP se rompe.

Hay dos bloqueos independientes:

- **AppArmor unconfined falla siempre**, con cualquier perfil seccomp: el
  kernel del anfitrión restringe los user namespaces sin privilegio para
  procesos no confinados por AppArmor, y el perfil `docker-default` es justo
  lo que se los concede. Por eso las dos combinaciones OK son confinadas.
- **El seccomp por defecto de Docker** bloquea los clones de namespaces que
  necesita el zygote, y falla incluso con AppArmor confinado.

El perfil personalizado parte del perfil predeterminado publicado por Moby
(`defaultAction: SCMP_ACT_ERRNO`, 60 entradas, 427 nombres de syscall únicos) y
añade una regla `SCMP_ACT_ALLOW` para `clone`, `clone3`, `unshare`, `setns`,
`chroot` y `pivot_root`. Seccomp no puede inspeccionar de forma segura la
estructura apuntada por el argumento de `clone3`, por lo que esa syscall se
autoriza sin filtrar flags. Con el perfil custom y AppArmor confinado, Chromium
arranca con su propio sandbox: es la combinación menos permisiva que pasa, y el
orden de la matriz en `image-test.yml` la elige para la prueba de humo.

Prueba de humo de esa ejecución (artefacto `image-test-results`): `/healthz`
respondió 200 en 1.04 s; MCP listó 3 herramientas (Code Mode por defecto);
`view_ok` fue `true` con 6 elementos; no hubo procesos root ni flag
`--no-sandbox`; Chromium y Xvnc estaban vivos; el perfil escribió 116 archivos;
la memoria fue 130.3 MiB en reposo y 130.3 MiB tras navegar (de 15.61 GiB); la
imagen midió 876,716,423 bytes; y el reinicio fue correcto (`restart_ok`).

El presupuesto de RAM (`bench/budget.toml`, artefacto `ram-results.json`) también
pasó: 156.7 MB activo, 153.9 MB en reposo ligero, 12.3 MB en reposo profundo
con hibernación, despertar en 1020.2 ms y 118.1 MB tras despertar. Sin fallos
de presupuesto.

Para repetir: `workflow_dispatch` sobre `Runtime image test` en la rama
deseada. El artefacto `image-test-results` contiene los JSON, los logs por
combinación y la copia del perfil seccomp usada.