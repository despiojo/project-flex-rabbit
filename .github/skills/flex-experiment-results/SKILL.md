---
name: flex-experiment-results
description: Registrar resultados reproducibles y límites medidos de una escena o experimento sin sobrescribir evidencia. Usar al documentar ensayos, rendimiento o cambios de estado de tareas.
---

# Registro de resultados

## 1. Capturar procedencia

Desde la raíz, identifica el código, el estado del árbol, la toolchain y el
hardware pertinente:

```powershell
git rev-parse HEAD
git status --short
rustc +1.99.1-x86_64-pc-windows-msvc -Vv
Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber
Get-CimInstance Win32_Processor | Select-Object -ExpandProperty Name
Get-CimInstance Win32_VideoController | Select-Object Name, DriverVersion
```

Si interviene el fork local, registra su base y la huella del diff; el
`Cargo.lock` no identifica su contenido:

```powershell
git -C third_party\rapier rev-parse HEAD
git -C third_party\rapier status --short
git -C third_party\rapier diff --binary HEAD | git hash-object --stdin
```

El diff incluye cambios preparados y no preparados, pero no archivos sin
seguimiento. Anota y conserva también esos archivos si son relevantes: el
commit por sí solo no los reproduce. Conserva la versión de Windows, la GPU
y el driver cuando afecten a la medición.

## 2. Guardar evidencia

- Añade una sección fechada al README del experimento o a `docs\`, sin
  reemplazar resultados anteriores. Usa nombres nuevos y exclusivos para
  grabaciones y mediciones; si existen, elige otros, nunca sobrescribas.
- Registra el comando completo, revisión, toolchain, hardware, perfil y
  features, escenario, semilla, timestep, duración, controles y número de
  muestras o repeticiones. Describe qué mide cada métrica y sus unidades.
- Incluye valores observados, umbrales, fallos y límites no medidos. Distingue
  estimaciones de contactos y tiempo CPU de mediciones reales de GPU;
  no extrapoles estabilidad o rendimiento más allá del ensayo.
- Si cambia el estado de una tarea, actualiza `docs\agentic.md` y
  `plan\architecture-engine-foundation-1.md`; el plan se escribe en inglés.
