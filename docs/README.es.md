<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../assets/brand/banner-dark.png">
  <img src="../assets/brand/banner-light.png" alt="GFNwebOS" width="720">
</picture>

**Un cliente nativo de GeForce NOW para televisores LG con webOS.**<br>
Sin navegador ni Chromium: el video va directo al decodificador por hardware del televisor, con una
interfaz pensada para el control remoto y los mandos.

[![CI](https://github.com/Maurxp/GFNwebOS/actions/workflows/ci.yml/badge.svg)](https://github.com/Maurxp/GFNwebOS/actions/workflows/ci.yml)
[![Última versión](https://img.shields.io/github/v/release/Maurxp/GFNwebOS?label=versi%C3%B3n)](https://github.com/Maurxp/GFNwebOS/releases/latest)
[![Licencia: GPL-3.0-or-later](https://img.shields.io/badge/licencia-GPL--3.0--or--later-blue)](../LICENSE)
![Plataforma: LG webOS 4 o más nuevo](https://img.shields.io/badge/plataforma-LG%20webOS%204%2B-a50034)
![Escrito en Rust](https://img.shields.io/badge/escrito%20en-Rust-b7410e)

[English](../README.md) · **Español**

</div>

> [!IMPORTANT]
> GFNwebOS es un proyecto **no oficial** de la comunidad. No está afiliado, respaldado ni patrocinado
> por NVIDIA, LG Electronics, ningún socio de GeForce NOW ni ninguna distribuidora de juegos. Necesitas
> tu propia membresía de GeForce NOW. Lee el [descargo de responsabilidad](#descargo-de-responsabilidad-y-marcas).

![La biblioteca en un televisor LG](screenshots/es/library.jpg)

## Contenido

- [Por qué GFNwebOS](#por-qué-gfnwebos)
- [Capturas](#capturas)
- [Funciones](#funciones)
- [Televisores compatibles](#televisores-compatibles)
- [Instalación](#instalación)
- [Actualizaciones](#actualizaciones)
- [Compilar desde el código](#compilar-desde-el-código)
- [Documentación](#documentación)
- [Hoja de ruta y pendientes](#hoja-de-ruta-y-pendientes)
- [Créditos](#créditos)
- [Descargo de responsabilidad y marcas](#descargo-de-responsabilidad-y-marcas)
- [Licencia](#licencia)

## Por qué GFNwebOS

Los televisores LG pueden abrir GeForce NOW en su navegador, pero un navegador en el pequeño
procesador ARM de un televisor añade latencia, pierde cuadros y no se entiende bien con un mando.
GFNwebOS es una app nativa escrita en Rust:

- **Decodificación por hardware** con el reproductor del propio televisor (Starfish): H.264, H.265,
  AV1 y HDR10, ajustado para baja latencia.
- **Una interfaz hecha para la TV**: carátulas grandes, foco que sigue las flechas del control, el
  Magic Remote como puntero y atajos con las teclas de colores.
- **Pensada para mandos**: los mandos Bluetooth se emparejan desde la app, y un mando puede hacer de
  mouse en los lanzadores que lo piden.
- **Lista para Latinoamérica**: interfaz en español, descripciones de juegos en español e inicio de
  sesión con operadores regionales de GeForce NOW como Digevo.

## Capturas

<table>
  <tr>
    <td width="50%"><img src="screenshots/es/detail.jpg" alt="Detalles de un juego"><br><sub><b>Detalles del juego</b>: descripción, insignias, versión de tienda y capturas</sub></td>
    <td width="50%"><img src="screenshots/es/accounts.jpg" alt="Selector ¿Quién va a jugar?"><br><sub><b>¿Quién va a jugar?</b>: cada cuenta guardada, con su proveedor</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/genres.jpg" alt="Filtro por género"><br><sub><b>Búsqueda, filtro por género y orden</b></sub></td>
    <td><img src="screenshots/es/viewer.jpg" alt="Visor de capturas"><br><sub><b>Visor de capturas a pantalla completa</b></sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/provider.jpg" alt="Elegir proveedor"><br><sub><b>Inicia sesión con NVIDIA o un operador regional</b></sub></td>
    <td><img src="screenshots/es/signin.jpg" alt="Iniciar sesión con un código"><br><sub><b>Inicia sesión desde el celular</b> con un código o código QR</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/settings.jpg" alt="Configuración"><br><sub><b>Configuración</b>: imagen, juego, general y Mi cuenta, por secciones</sub></td>
    <td><img src="screenshots/es/controllers.jpg" alt="Emparejar un mando"><br><sub><b>Empareja mandos Bluetooth</b> desde la app</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/queue.jpg" alt="En la fila"><br><sub><b>Posición en la fila</b> mientras se asigna un PC en la nube</sub></td>
    <td><img src="screenshots/es/conflict.jpg" alt="Ya hay una sesión"><br><sub><b>Reanuda o reemplaza</b> una sesión que sigue abierta</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/stats.jpg" alt="Estadísticas"><br><sub><b>Estadísticas</b>: cuadros que llegan y que se muestran, tasa de bits, ping, retraso del mando y de pantalla</sub></td>
    <td><img src="screenshots/es/menu.jpg" alt="Menú del juego"><br><sub><b>Menú en el juego</b>: modo mouse, teclado, estadísticas, terminar sesión</sub></td>
  </tr>
  <tr>
    <td><img src="screenshots/es/account.jpg" alt="Mi cuenta"><br><sub><b>Mi cuenta</b>: membresía, tiempo de juego restante y la mejor imagen que incluye</sub></td>
    <td><img src="screenshots/es/diagnostics.jpg" alt="Diagnóstico"><br><sub><b>Diagnóstico</b>: un informe que tu celular descarga con un código QR</sub></td>
  </tr>
  <tr>
    <td colspan="2"><img src="screenshots/es/update.jpg" alt="Nueva versión disponible"><br><sub><b>Actualizaciones desde la TV</b>: las novedades en tu idioma, y "Actualizar ahora" o "Más tarde"</sub></td>
  </tr>
</table>

<sub>Las capturas vienen del simulador de escritorio, que dibuja lo mismo que la TV, con datos de
ejemplo. Los nombres y carátulas de los juegos pertenecen a sus dueños; ver el
[descargo](#descargo-de-responsabilidad-y-marcas).</sub>

## Funciones

### Cuentas e inicio de sesión
- Inicia sesión desde el celular con un código o un QR; la sesión se mantiene entre usos.
- Inicia sesión con **NVIDIA** o con un **operador regional de GeForce NOW** (Digevo, ABYA, bro.game,
  Cloud.GG, GAME+ y otros), cada uno con sus regiones de servidores.
- Selector **"¿Quién va a jugar?"**: varias cuentas guardadas a la vez, cada una con una imagen de
  color, su correo y su proveedor, y un **+** para agregar otra. Al elegir una se carga su biblioteca, y
  la app abre con la última usada la próxima vez.

### Biblioteca
- Tu biblioteca de GeForce NOW con carátulas, etiquetas **HDR**, búsqueda, filtro por género y orden
  (jugados recientemente o A–Z, que se recuerda).
- Una **pantalla de detalles** por juego: descripción, clasificación por edad, fecha de lanzamiento,
  última vez jugado, distribuidora y desarrolladora, insignias **RTX / Reflex / HDR**, la versión de
  tienda que se abre (Steam, Epic, GOG…) y un visor de capturas a pantalla completa.
- La tecla **verde** del control, o X/□ en un mando, inicia el juego seleccionado desde la
  cuadrícula. LB/RB (L1/R1) avanzan una página, y al dejar presionada una dirección se sigue moviendo.

### Streaming
- Decodificación por hardware con **Starfish**: H.264, H.265, AV1 (en televisores que lo admiten) y
  **HDR10**. En webOS 5 y posteriores el reproductor **NDL** los reproduce todos con menos
  retraso, con suavizado de cuadros opcional; en TVs anteriores reproduce H.264. Si falla, vuelve a Starfish.
- Ajustes para baja latencia: contenido `WEBRTC`, marcas de tiempo en una cuadrícula pareja, un búfer
  pequeño, la búsqueda de Wi-Fi Direct en pausa durante el juego, el video descifrado con las
  instrucciones AES del procesador de la TV, NVIDIA Reflex en cualquier tasa de cuadros y el modo de
  imagen **Juego** de la TV durante la partida, en SDR y HDR, que se devuelve al terminar.
- **4K a 60 fps** y **1080p a 120 fps**, si la membresía y el juego los ofrecen: a 120 fps la imagen
  llega a la pantalla unos 20 ms antes, incluso en una TV de 60 Hz. Desde webOS 6, también **1440p a
  120 fps**, con H.265. 4K necesita H.265 o AV1; H.264 llega hasta 1440p.
- Configuración por secciones: **Imagen** (resolución de 720p a 4K, 30/60/120 fps, tasa de bits de 10
  a 75 Mbps, o 100 si la TV lo declara, 50 por defecto, códec, HDR, reproductor de video), **Juego**
  (región del servidor por proveedor, con el ping de cada región y, en Automática, cuál tiene el menor
  ping en ese momento, Steam en Big Picture o en escritorio, el modo Juego de la TV, la vibración del
  mando y su prueba), **General** (idioma, botones en pantalla, diagnóstico) y **Mi cuenta**. Solo se
  ofrece lo que el decodificador de tu TV puede reproducir y lo que incluye tu membresía.
- **Mi cuenta**: la membresía, el tiempo de juego restante, cuándo termina el periodo y la mejor
  imagen que incluye.
- El HDR se pide solo para juegos que lo tienen, y la transmisión mantiene la resolución elegida.
- Posición en la fila, y **reanudar o reemplazar** cuando ya hay una sesión abierta.
- Estadísticas en pantalla (tecla roja): resolución, servidor, cuadros que llegan y cuadros que
  muestra la TV, cuadros tarde, tasa de bits, ping, retraso del mando, jitter, pérdida de paquetes y
  retraso de pantalla.
- Reproducción robusta: el decodificador se reabre tras volver de otra app, cuando un juego cambia de
  resolución o de HDR a SDR, y cuando dejan de llegar cuadros. Las pérdidas cortas de paquetes se
  reparan sin pausas.
- Si el internet se cae un momento, la app vuelve sola a la misma partida cuando es posible. Si sales
  del juego desde su propio menú, la app vuelve a tu biblioteca.
- **Home pausa el juego**: fuera de pantalla se corta el sonido del juego y los mandos manejan los
  menús de la TV. Si vuelves antes de un minuto, sigues jugando; después, la app retoma tu lugar sin
  fila. Tras 10 minutos fuera, la sesión se cierra para no gastar tu tiempo de juego.

### Controles
- **Mandos Bluetooth** emparejados desde la pantalla Controles de la app (algunos televisores LG, como el
  C9, no emparejan mandos desde su propio menú). Se empareja una vez y vuelve a conectarse al encenderlo
  con la app abierta. Probado con un DualSense y un mando de Xbox One.
- **Tus botones en pantalla**: el pie de cada pantalla nombra los botones de lo último que usaste: un
  mando de Xbox, uno de PlayStation o el control remoto. En Configuración puedes fijar uno.
- **Menú en el juego**: Atrás en el control remoto, o el botón PS/Xbox del mando.
- **Modo mouse**: elige "Usar como ratón" en el menú del juego. La palanca o las flechas del control
  mueven el puntero, A hace clic, B clic derecho, la palanca derecha desplaza.
- El **Magic Remote** como mouse, a la escala de la transmisión; el puntero se oculta si no se usa.
- **Teclas de colores**: roja para estadísticas, verde para el teclado en pantalla (o Jugar en la
  biblioteca), azul para clic derecho. Las letras, números y símbolos del teclado en pantalla llegan
  al juego como pulsaciones de teclas, así que también los toman las casillas de códigos que solo
  leen teclas; las tildes y la ñ van como texto. Con un control sin teclas de colores, las
  estadísticas y el teclado están en el menú del juego.
- **Vibración** para mandos tipo Xbox conectados por cable USB, y en webOS 26 también para los tipo
  PlayStation por Bluetooth, con un interruptor y una prueba en
  Configuración.
- La TV no se suspende mientras se usa un mando.

### Idioma
- Inglés y **español (Latinoamérica)**; sigue el idioma de la TV hasta que se elija uno.
- Géneros y descripciones de los juegos en el idioma elegido; los juegos se piden en español
  (Latinoamérica, México y luego España) cuando el servicio lo ofrece.

### Ayuda
- **Diagnóstico**, en Configuración, crea un informe de las tres últimas ejecuciones de la app, la
  TV, su red y tus ajustes, sin correos, contraseñas ni el nombre del Wi-Fi. Un celular en el mismo Wi-Fi lo
  descarga escaneando un código QR, para enviarlo al desarrollador cuando algo falla.

### Actualizaciones
- La versión, el commit y la fecha al pie de Configuración.
- Revisa si hay [versiones nuevas](https://github.com/Maurxp/GFNwebOS/releases) al abrir y dos veces
  al día. Si hay una, muestra las novedades en el idioma de la interfaz y ofrece **Actualizar ahora** o
  **Más tarde**. Nada se instala hasta que tú lo elijas.
- La app descarga, verifica e instala la actualización y se vuelve a abrir sola, sin root ni otras
  apps. Si una TV no lo permite, un QR lleva a la descarga.

## Televisores compatibles

GFNwebOS funciona en **televisores LG con webOS 4 o más nuevo**, instalado en modo desarrollador o en
una TV con root. Se prueba en dos televisores, con webOS 4.10 (2019) y webOS 26; el proyecto original
jugó en webOS 4.5 y un usuario juega en webOS 23. Desde la 1.4.1 la app lee los mensajes del
reproductor de video como los numeran webOS 5 y posteriores
([notas técnicas](TECHNICAL-NOTES.md#webos-5-and-newer)).

Las versiones intermedias (webOS 5, 6, 22, 24 y 25) aún no las ha probado este proyecto y deberían
funcionar, pero un modelo todavía podría no abrir o no reproducir. Si pruebas una, ayuda un
[reporte](https://github.com/Maurxp/GFNwebOS/issues) con el modelo y la versión de webOS, y el informe
de Configuración → General → Diagnóstico.

| Televisor | Placa | webOS | Estado |
| --- | --- | --- | --- |
| LG 65UM7400PDA (2019) | k5lp (Realtek) | 4.10.2 | ✅ TV de pruebas principal: inicio de sesión, biblioteca, streaming SDR y HDR, 4K60 y 1080p120, mandos, Wi-Fi |
| LG OLED55C9PLA (2019) | O18 | 4.5 | ✅ Probado por el proyecto original, ver [notas técnicas](TECHNICAL-NOTES.md#tested-hardware) |
| Otros modelos | | 4.x | ❔ Debería funcionar; se agradecen reportes |
| LG 75NU855BPSA | RTD2875Q (Realtek) | webOS 26 (11.0.1) | ✅ Segunda TV de pruebas: streaming SDR y HDR, 4K60, 1440p120 y 1080p120, mandos Bluetooth, los tipo PlayStation con vibración |
| Challenger LED43HWSMARTBT (no es LG) | | webOS 23 (8.4.9) | ⚠️ Reportado por un usuario, por último con la 1.4.2: reproduce 1080p60 en H.265 y AV1, con un mando tipo Xbox por cable |
| Otros modelos | | 5 o más nuevo | ❔ Debería funcionar; se agradecen reportes |

> [!NOTE]
> Los televisores 2019 con **placa Realtek (k5lp, k3lp)**, como la serie UM7400, necesitan **root** y el
> [Homebrew Channel](https://github.com/webosbrew/webos-homebrew-channel): su caja de arena (sandbox) no
> incluye un dispositivo que el decodificador necesita, y la app lo repara al iniciar con el servicio del
> Homebrew Channel. Detalles en las [notas técnicas](TECHNICAL-NOTES.md#2019-tvs-with-a-realtek-board-k5lp-k3lp).

## Instalación

1. **Descarga** `io.github.gfnwebos_<versión>_arm.ipk` de la
   [última versión](https://github.com/Maurxp/GFNwebOS/releases/latest). La versión también trae su
   SHA-256 en `SHA256SUMS`.
2. **Activa el modo desarrollador** de la TV, o usa una TV con root. La
   [guía de webosbrew](https://www.webosbrew.org/devmode/) lo explica paso a paso.
3. **Instala el `.ipk`** con cualquiera de estos:
   - [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop), para PC y Android;
   - la CLI de webOS de LG: `ares-install io.github.gfnwebos_<versión>_arm.ipk`;
   - o el script de este repositorio, por el ssh de desarrollador de la TV:

     ```sh
     GFN_TV=<ip-de-la-tv> scripts/tv-install.sh --launch
     ```

     Instala el `.ipk` de `build/` cuya versión coincide con `pkg/appinfo.json`.
     [docs/BUILDING.md](BUILDING.md#installing-on-a-tv) explica cómo obtener la llave ssh de la TV.

La app aparece en el lanzador como **GFN webOS**.

> [!IMPORTANT]
> **`-5: ipk verified failed`** al instalar: usa la versión **1.2.1 o una más nueva**. Las TV con webOS 5
> rechazan los paquetes de las anteriores. Si sigue pasando, revisa que la fecha y la hora de la TV estén bien.

> [!TIP]
> En modo desarrollador la sesión vence si no la extiendes en la app Developer Mode de LG, y las apps
> instaladas así se borran cuando vence. Una TV con root no tiene ese límite.

## Actualizaciones

Cuando sale una versión nueva, sus notas son lo primero que muestra la app al abrir. Elige **Actualizar
ahora**: la app descarga el paquete de GitHub, verifica su SHA-256, lo instala y se vuelve a abrir, en
menos de un minuto. Con **Más tarde** no vuelve a preguntar por esa versión, solo cuando salga otra más
nueva; la flecha verde de la cabecera abre la ventana cuando quieras. Siempre instala la última
versión, aunque te hayas saltado otras. Conservas tus cuentas y ajustes.

Funciona igual en modo desarrollador y en una TV con root. Si la tuya no lo permite, la ventana muestra
un QR: escanéalo, descarga el nuevo `.ipk` e [instálalo](#instalación) como la primera vez, **encima de
la app que ya tienes**. No la borres antes.

> [!NOTE]
> La versión 1.0.0 no puede actualizarse sola: instala una vez a mano la versión más reciente, encima de ella.

Cada versión y sus cambios están en el [registro de cambios](../CHANGELOG.md).

## Compilar desde el código

La compilación para la TV corre en Linux o macOS (en Windows, con WSL 2) con Rust nightly y el NDK de
webosbrew; se incluye una imagen de Docker lista, y la misma interfaz corre como **simulador de
escritorio**.

```sh
git clone https://github.com/Maurxp/GFNwebOS.git
cd GFNwebOS
scripts/build-ipk.sh        # → build/io.github.gfnwebos_<versión>_arm.ipk
```

Requisitos, Docker, el simulador y las pruebas: **[docs/BUILDING.md](BUILDING.md)** (en inglés).

## Documentación

La documentación técnica está en inglés:

| Documento | Contenido |
| --- | --- |
| [docs/BUILDING.md](BUILDING.md) | Herramientas, compilar el `.ipk`, Docker, simulador, pruebas, instalar por ssh |
| [docs/RELEASING.md](RELEASING.md) | Versionamiento y cómo se publica una versión (y su `.ipk`) |
| [docs/ARCHITECTURE.md](ARCHITECTURE.md) | Cómo encajan los crates y qué viene de OpenNOW |
| [docs/TECHNICAL-NOTES.md](TECHNICAL-NOTES.md) | Lo aprendido en televisores reales: decodificador, congelamientos, latencia, Wi-Fi |
| [docs/CONTRIBUTING.md](CONTRIBUTING.md) | Reportar problemas, probar otros televisores, enviar cambios |
| [docs/SECURITY.md](SECURITY.md) | Reportar una vulnerabilidad, y qué hace la app con tu cuenta |
| [CHANGELOG.md](../CHANGELOG.md) | Todas las versiones |

## Hoja de ruta y pendientes

El núcleo de OpenNOW puede hacer esto, pero GFNwebOS aún no lo ofrece:

- Explorar el catálogo de la tienda, favoritos y colecciones (solo se muestra tu biblioteca).
- Vincular y sincronizar cuentas de Steam, Epic o Ubisoft.
- PIN parental.
- Micrófono y chat de voz; capturas y grabación.

Las cuentas gratuitas funcionan, según reportó un usuario con cuentas de Digevo y NVIDIA; la mayoría
de modelos de TV aún no se han probado. 4K y 120 fps se probaron solo en dos TV
([notas técnicas](TECHNICAL-NOTES.md#4k-and-120-fps)).
Los reportes y pull requests son bienvenidos: ver [docs/CONTRIBUTING.md](CONTRIBUTING.md).

## Créditos

GFNwebOS lo desarrolla **Mauricio Perdomo** ([@Maurxp](https://github.com/Maurxp)). Se apoya en el
trabajo de estos proyectos y personas, cuyas licencias se respetan en
[THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md):

- **[duffpl/gfn-webos](https://github.com/duffpl/gfn-webos)** de **Błażej Pachut** (GPL-3.0-or-later):
  el cliente nativo de webOS en el que se basa este proyecto: su interfaz, controles, reproducción con
  Starfish y NDL, el simulador de escritorio y la compilación y CI.
- **[OpenNOW](https://github.com/OpenCloudGaming/OpenNOW)** de Zortos y colaboradores (MIT): el núcleo
  de GeForce NOW (inicio de sesión, biblioteca, sesiones, fila) y el motor de streaming, a través de la
  rama webOS de [duffpl/OpenNOW](https://github.com/duffpl/OpenNOW).
- **[PlxNative](https://github.com/GLinnik21/plx-native)** de Gleb Linnik y colaboradores
  (GPL-3.0-or-later): el puente en C al reproductor Starfish, el `getauxval` de compatibilidad y gran
  parte de lo que se sabe del firmware multimedia y las teclas del control de LG.
- **[moonlight-tv](https://github.com/mariotaku/moonlight-tv)** y **[ss4s](https://github.com/mariotaku/ss4s)**
  de Mariotaku: los ajustes de baja latencia de Starfish y el camino de video NDL.
- **[mik3rogerz/gfn-webos](https://github.com/mik3rogerz/gfn-webos)**: inicio de sesión con socios de
  GeForce NOW.
- **[BelkaDev](https://github.com/BelkaDev/gfn-webos)**: HDR solo en juegos que lo tienen, y mantener la
  resolución de la transmisión.
- **[webosbrew](https://www.webosbrew.org/)**: el Homebrew Channel, el NDK y la documentación que hacen
  posible el homebrew en televisores LG, y la reparación del sandbox en televisores Realtek.
- **[Inter](https://rsms.me/inter/)** de Rasmus Andersson (SIL OFL 1.1) e íconos de
  **[Streamline](https://streamlinehq.com)** (CC BY 4.0) e **[Ionicons](https://ionic.io/ionicons)** (MIT).

## Descargo de responsabilidad y marcas

GFNwebOS es un proyecto independiente y no oficial, hecho para uso personal y educativo. **No está
afiliado, respaldado, patrocinado ni relacionado** con NVIDIA Corporation, LG Electronics, Digevo ni
ningún otro socio de GeForce NOW, Valve, Epic Games, ni ninguna desarrolladora o distribuidora de
juegos.

- **NVIDIA**, **GeForce NOW**, **RTX** y **Reflex** son marcas de NVIDIA Corporation. **LG** y **webOS**
  son marcas de LG Electronics. **Steam**, **Epic Games Store** y los demás nombres de tiendas son marcas
  de sus dueños.
- Los títulos, carátulas, capturas y logotipos de juegos que aparecen en la app y en las imágenes de
  este repositorio son propiedad de sus respectivas distribuidoras y desarrolladoras. Se cargan desde
  el servicio de GeForce NOW y aparecen aquí solo para mostrar cómo funciona la app. **Todas las demás
  marcas registradas, logotipos y derechos de autor pertenecen a sus respectivos dueños.**
- La app usa los mismos servicios que los clientes oficiales y requiere tu propia cuenta y membresía de
  GeForce NOW. No evita ninguna suscripción, fila ni restricción regional. Su uso puede estar sujeto a
  los términos de servicio de GeForce NOW y de tu proveedor; la usas bajo tu propio riesgo.
- Instalar apps en modo desarrollador o en una TV con root es tu decisión y responsabilidad. El
  software se ofrece **"tal cual", sin garantía de ningún tipo**, como dice la licencia.

Si eres titular de derechos y quieres que se retire algo de este repositorio,
[abre un issue](https://github.com/Maurxp/GFNwebOS/issues).

## Licencia

GFNwebOS es software libre bajo la **GNU General Public License v3.0 o posterior**; ver [LICENSE](../LICENSE).
Algunas partes vienen de otros proyectos con sus propias licencias (OpenNOW: MIT; los archivos C de
PlxNative: GPL-3.0-or-later; Inter: OFL 1.1; íconos de Streamline: CC BY 4.0), listadas en
[THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).
