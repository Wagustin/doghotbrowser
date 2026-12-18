# Seguridad de Chromium en la imagen

El workflow `Runtime image test` compara estas combinaciones en Ubuntu 24.04,
sin cambiar sysctls. `OK` significa que `/healthz` respondió 200 y Chromium
permaneció vivo. Los valores medidos para el commit se publican en el artefacto
`image-test-results/security-results.json` junto con los logs.

| Seccomp | AppArmor confinado | AppArmor unconfined |
| --- | --- | --- |
| Docker por defecto | Medido por CI | Medido por CI |
| Perfil Doghot derivado del predeterminado | Medido por CI | Medido por CI |
| unconfined | Medido por CI | Medido por CI |

La recomendación se determina por la primera combinación exitosa en este orden:
perfil Doghot confinado, perfil Doghot con AppArmor unconfined, Docker por
defecto con AppArmor unconfined y finalmente seccomp unconfined. La evidencia
del job manda sobre esta tabla de plantilla; los resultados se archivan para
cada ejecución.

El perfil personalizado parte del perfil predeterminado publicado por Moby.
Añade `clone` con `CLONE_NEWUSER`, y `clone3`, `unshare` y `setns`. Seccomp no
puede inspeccionar de forma segura la estructura apuntada por el argumento de
`clone3`, por lo que esa syscall se autoriza sin filtrar flags. El workflow
prueba el perfil efectivo y almacena el JSON usado como artefacto.
