# Changelog

Every release of GFNwebOS, newest first, in English and Spanish. The section of a version is also
its release notes on GitHub and in the app's "New version" window on the TV, so keep each line short.

Todas las versiones de GFNwebOS, de la más reciente a la más antigua, en inglés y español. La sección
de cada versión es también su nota en GitHub y en la ventana "Nueva versión" de la app en la TV, así
que cada línea debe ser corta.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/). How a release is made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

### English

Everything new in the original GFNwebOS up to its 1.4.3.

#### Added
- Home pauses the game: off screen its sound stops and your controllers work the TV's menus. Back within a minute, you go on playing; after that, the app takes your seat up again without a queue. After 10 minutes away the session closes so it doesn't spend your playtime.
- Settings show each server region's ping, and with Automatic they name the region with the lowest ping at that moment.
- The foot of each screen shows the buttons of your controller, Xbox or PlayStation, or of your remote. Settings, General lets you choose one.
- Hold a direction on a controller to keep moving. LB/RB (L1/R1) jump a page in the library and change section in Settings.
- **Try the vibration** in Settings, Play. On webOS 26, PlayStation-type controllers vibrate over Bluetooth too.

#### Changed
- Letters, numbers and symbols typed on the on-screen keyboard reach the game as key presses, so verification code boxes take them.
- If a TV can't play 1440p at 120 fps, the setting goes back to 60 fps and a message says so.
- When the account starts playing on another device, the app says so.

#### Fixed
- Closing the app off screen or during a game no longer crashes.
- The TV gets its picture mode back after a game that ended in HDR.
- Vibration stops when it should and goes to the right motor on PlayStation-type controllers.
- A button no longer stays held when the controller loses events.

### Español

Todo lo nuevo del GFNwebOS original hasta su versión 1.4.3.

#### Novedades
- Home pausa el juego: fuera de pantalla se corta su sonido y tus mandos manejan los menús de la TV. Si vuelves antes de un minuto, sigues jugando; después, la app retoma tu lugar sin fila. Tras 10 minutos fuera, la sesión se cierra para no gastar tu tiempo de juego.
- Configuración muestra el ping de cada región del servidor, y en Automático dice cuál tiene el menor ping en ese momento.
- El pie de cada pantalla muestra los botones de tu mando, Xbox o PlayStation, o de tu control remoto. En Configuración, General puedes elegir uno.
- Deja presionada una dirección en el mando para seguir moviéndote. LB/RB (L1/R1) avanzan una página en la biblioteca y cambian de sección en Configuración.
- **Probar la vibración** en Configuración, Juego. En webOS 26, los mandos tipo PlayStation también vibran por Bluetooth.

#### Cambios
- Las letras, números y símbolos del teclado en pantalla llegan al juego como pulsaciones de teclas, así que las casillas de códigos de verificación los reciben.
- Si una TV no puede reproducir 1440p a 120 fps, el ajuste vuelve a 60 fps y un mensaje lo dice.
- Cuando la cuenta empieza a jugar en otro dispositivo, la app lo dice.

#### Correcciones
- Cerrar la app en segundo plano o durante una partida ya no la hace fallar.
- La TV recupera su modo de imagen después de un juego que terminó en HDR.
- La vibración para cuando debe y llega al motor correcto en los mandos tipo PlayStation.
- Un botón ya no queda presionado cuando el mando pierde eventos.

## [1.4.6] - 2026-12-23

### English

#### Added
- 10-bit colour in games without HDR, for smoother skies and dark scenes: the HDR setting has two new choices, "Off, 10-bit colour" and "On, 10-bit always". Off unless you choose it, as some TVs show a broken picture with it. Needs H.265.

#### Changed
- Each frame reaches the video player sooner, most of all in busy 4K scenes, which leaves smoothing more time to hide late ones.
- The NDL player shows frames at even times, and the stream's work goes ahead of the TV's other programs where the TV allows it.
- The diagnostics log says how late the late frames were.

### Español

#### Novedades
- Color de 10 bits en juegos sin HDR, para cielos y escenas oscuras más suaves: el ajuste HDR tiene dos opciones nuevas, «Desactivado, 10 bits» y «Activado, siempre 10 bits». Viene desactivado, porque algunas TV muestran mal la imagen. Necesita H.265.

#### Cambios
- Cada cuadro llega antes al reproductor de video, sobre todo en escenas 4K con mucho movimiento, lo que deja más tiempo al suavizado para ocultar los tardíos.
- El reproductor NDL muestra los cuadros a tiempos regulares, y el trabajo de la transmisión pasa antes que los demás programas de la TV si esta lo permite.
- El registro de diagnóstico dice cuánto se retrasaron los cuadros tardíos.

## [1.4.5] - 2026-12-23

### English

#### Added
- The NDL video player on webOS 5 and later, with H.264, H.265, AV1 and HDR. It shows each picture almost as soon as it arrives: 4K on an LG OLED A1 responds noticeably faster than with Starfish. New installs use it; otherwise choose it in Settings, Picture, Video player.
- Frame smoothing for NDL: "Smoothed ×1" holds each picture back by one frame (17 ms at 60 fps) and "Smoothed ×2" by two, to hide the ones Wi-Fi delivers late.
- Quitting a game closes the stream and returns to the game's page, instead of trying to reconnect.

#### Changed
- The diagnostics log estimates how many frames repeat the one before, to tell a game's own stutter from the stream's.

### Español

#### Novedades
- El reproductor de video NDL en webOS 5 y posteriores, con H.264, H.265, AV1 y HDR. Muestra cada imagen casi al llegar: el 4K en una LG OLED A1 responde bastante más rápido que con Starfish. Las instalaciones nuevas lo usan; en las demás se elige en Configuración, Imagen, Reproductor de video.
- Suavizado de cuadros para NDL: «Suavizado ×1» retiene cada imagen un cuadro (17 ms a 60 fps) y «Suavizado ×2» dos, para ocultar las que el Wi-Fi entrega tarde.
- Al salir de un juego se cierra la transmisión y se vuelve a la ficha del juego, en lugar de intentar reconectar.

#### Cambios
- El registro de diagnóstico estima cuántos cuadros repiten el anterior, para distinguir los tirones del propio juego de los de la transmisión.

## [1.4.4] - 2026-12-19

### English

#### Added
- 1440p at 120 fps, where the membership and the game offer it: about 30 ms display lag on an LG OLED A1, against 60–90 ms at 4K.
- Bitrates of 60, 75 and 100 Mbps, up to what GeForce NOW Ultimate streams at. Above 50 Mbps needs strong 5 GHz Wi-Fi or a cable.

### Español

#### Novedades
- 1440p a 120 fps, si la suscripción y el juego lo ofrecen: unos 30 ms de retraso de imagen en una LG OLED A1, frente a 60–90 ms en 4K.
- Bitrates de 60, 75 y 100 Mbps, hasta lo que transmite GeForce NOW Ultimate. Por encima de 50 Mbps hace falta Wi-Fi de 5 GHz fuerte o un cable.

## [1.4.3] - 2026-12-19

### English

#### Fixed
- 4K with H.264 no longer leaves "Starting the stream" on screen while the sound plays: the TV's decoder takes NVIDIA's 4K H.264 without showing a picture, so H.264 now goes up to 1440p and 4K uses H.265 or AV1.
- A stream whose decoder never shows a picture ends after about 15 seconds with a message, instead of waiting for good.

### Español

#### Correcciones
- 4K con H.264 ya no deja «Iniciando la transmisión» en pantalla mientras suena el audio: el decodificador de la TV acepta el H.264 4K de NVIDIA sin mostrar imagen, así que H.264 llega ahora hasta 1440p y 4K usa H.265 o AV1.
- Una transmisión cuyo decodificador nunca muestra imagen termina tras unos 15 segundos con un mensaje, en lugar de esperar para siempre.

## [1.4.2] - 2026-12-19

### English

#### Fixed
- The Xbox Elite Series 2 controller works in games. It also declares keyboard keys, so it was taken for a TV remote and its buttons reached the app as remote keys.

#### Changed
- The diagnostics report lists each input device's buttons and axes, and the log says when a device with a stick isn't taken as a controller.
- The video codec setting explains that H.265 responds fastest on LG TVs: with H.264 or AV1 the TV shows each picture about 120 ms after it arrives instead of 50.
- The log describes the stream's sequence header (how many frames it lets the decoder hold back), to look into the extra delay of H.264 and AV1.

### Español

#### Correcciones
- El mando Xbox Elite Series 2 funciona en los juegos. También declara teclas de teclado, así que se tomaba por un mando de la TV y sus botones llegaban a la app como teclas del mando de la TV.

#### Cambios
- El informe de diagnóstico muestra los botones y ejes de cada dispositivo de entrada, y el registro indica cuándo un dispositivo con stick no se toma como mando.
- El ajuste de códec de video explica que H.265 responde más rápido en las TV LG: con H.264 o AV1 la TV muestra cada imagen unos 120 ms después de llegar en lugar de 50.
- El registro describe la cabecera de secuencia del stream (cuántos fotogramas deja retener al decodificador), para investigar el retraso extra de H.264 y AV1.

## [1.4.1] - 2026-12-19

### English

#### Added
- Install and update the app from the Homebrew Channel: add this fork's repository in its Settings.

#### Changed
- Updates now come from this fork (AdmiralJunkie/GFNWebOS-webOS-6).

#### Fixed
- webOS 5 and newer: HDR switching, HDR Game mode and the frames-shown stat now work.

### Español

#### Novedades
- Instala y actualiza la app desde el Homebrew Channel: añade el repositorio de este fork en sus Ajustes.

#### Cambios
- Las actualizaciones llegan ahora de este fork (AdmiralJunkie/GFNWebOS-webOS-6).

#### Correcciones
- webOS 5 y posteriores: ya funcionan el cambio a HDR, el modo Juego HDR y la estadística de fotogramas mostrados.

## [1.4.0] - 2026-12-19

### English

#### Added
- 4K at 60 fps and 1080p at 120 fps, if your membership and the game offer them.
- At 120 fps the picture reaches the screen about 20 ms sooner, even on a 60 Hz TV.
- The TV switches to its Game picture mode while you play, in SDR and HDR, and back afterwards.
- Vibration for controllers on a USB cable, with a switch in Settings.
- The stats show frames arriving, frames the TV shows, late frames and the controller delay.
- **My account** in Settings: your membership, the play time left, when the period ends and the best picture it includes.
- **Diagnostics** in Settings: a report of the app's last runs, your TV and your settings, without e-mail addresses or passwords, that your phone downloads with a QR code to send to the developer.
- The app keeps a log of its last three runs, which survives turning the TV off.

#### Changed
- Settings are arranged in sections (Picture, Play, General and My account) with a bar at the top.
- Each account keeps its own settings.
- Settings offer only what your TV can play and your membership includes, so a Performance account isn't offered 4K or 120 fps.
- The maximum bitrate starts at 50 Mbps.
- Controller presses reach the game up to 10 ms sooner.
- NVIDIA Reflex is asked for at every frame rate, not only at 120 fps.
- The stats no longer show the decode time on the TV: it didn't measure the decoding.

#### Fixed
- 4K games ended at once with a decoder error.
- 1080p at 120 fps showed coloured noise instead of the game.

### Español

#### Novedades
- 4K a 60 fps y 1080p a 120 fps, si tu membresía y el juego los ofrecen.
- A 120 fps la imagen llega a la pantalla unos 20 ms antes, incluso en una TV de 60 Hz.
- La TV pasa a su modo de imagen Juego mientras juegas, en SDR y HDR, y vuelve al terminar.
- Vibración para mandos conectados por cable USB, con un interruptor en Ajustes.
- Las estadísticas muestran los cuadros que llegan, los que muestra la TV, los que llegan tarde y el retraso del mando.
- **Mi cuenta** en Ajustes: tu membresía, el tiempo de juego restante, cuándo termina el periodo y la mejor imagen que incluye.
- **Diagnóstico** en Ajustes: un informe de las últimas ejecuciones de la app, tu TV y tus ajustes, sin correos ni contraseñas, que tu celular descarga con un código QR para enviarlo al desarrollador.
- La app guarda un registro de sus tres últimas ejecuciones, que sobrevive a apagar la TV.

#### Cambios
- Ajustes se organiza por secciones (Imagen, Juego, General y Mi cuenta) con una barra arriba.
- Cada cuenta guarda sus propios ajustes.
- Ajustes solo ofrece lo que tu TV puede reproducir y lo que incluye tu membresía, así que a una cuenta Performance no se le ofrece 4K ni 120 fps.
- La tasa de bits máxima empieza en 50 Mbps.
- Las pulsaciones del mando llegan al juego hasta 10 ms antes.
- NVIDIA Reflex se pide en cualquier tasa de cuadros, no solo a 120 fps.
- Las estadísticas ya no muestran el tiempo de decodificación en la TV: no medía la decodificación.

#### Correcciones
- Los juegos en 4K se cerraban al instante con un error del decodificador.
- 1080p a 120 fps mostraba ruido de colores en vez del juego.

## [1.3.0] - 2026-12-16

### English

#### Changed
- If the connection to the server is lost, the app tries to return to your game by itself instead of ending it.
- Bluetooth controllers you have already paired connect again by themselves: just switch them on with the app open.

#### Fixed
- A network failure of an instant no longer ends the game.
- Some controllers, such as the Xbox One's, had to be paired again every time the TV was switched off.
- Connecting a controller from the Controllers screen no longer clashes with a search under way.

### Español

#### Cambios
- Si se pierde la conexión con el servidor, la app intenta volver sola a tu partida en vez de cerrarla.
- Los mandos Bluetooth que ya emparejaste vuelven a conectarse solos: basta con encenderlos con la app abierta.

#### Correcciones
- Un fallo de red de un instante ya no cierra el juego.
- Algunos mandos, como el de Xbox One, había que emparejarlos de nuevo cada vez que se apagaba la TV.
- Conectar un mando desde la pantalla Controles ya no choca con una búsqueda en curso.

## [1.2.1] - 2026-12-16

### English

#### Fixed
- The package no longer has the dates that made TVs with webOS 5 refuse it with "-5: ipk verified failed". Whether games play there is still unknown.

### Español

#### Correcciones
- El paquete ya no lleva las fechas por las que las TV con webOS 5 lo rechazaban con "-5: ipk verified failed". Aún no se sabe si allí los juegos funcionan.

## [1.2.0] - 2026-12-16

### English

#### Changed
- Less lag (about 8 ms on an LG UM7400) and half the processor use while playing: the TV's hardware now decrypts the video.
- Short losses on the Wi-Fi are repaired without a pause, for about 10% more data. Longer ones recover sooner.
- GFNwebOS has its own logo, sharp on the TV's home screen.
- Every account in "Who's playing?" shows its e-mail address the same way, with the domain below.
- Holding Start no longer turns the mouse on or off, so games get that button: use the in-game menu (Back, or the PS/Xbox button).
- A smaller package, 8.6 MB instead of 10: parts of OpenNOW only a PC uses are gone.

#### Fixed
- The picture no longer turns blocky, more and more, while a menu or a scene stands still.
- A game could start without any sound, until the app was opened again.
- Changing the order, the genre or the search leaves the library at the top, not halfway down.

### Español

#### Cambios
- Menos retraso (unos 8 ms en una LG UM7400) y la mitad de uso del procesador al jugar: ahora el hardware de la TV descifra el video.
- Las pérdidas cortas en el Wi-Fi se reparan sin pausas, con cerca de un 10 % más de datos. Las más largas se recuperan antes.
- GFNwebOS tiene su propio logo, nítido en la pantalla de inicio de la TV.
- Todas las cuentas de "¿Quién va a jugar?" muestran su correo igual, con el dominio debajo.
- Mantener Start ya no activa ni quita el ratón, así el juego recibe ese botón: usa el menú del juego (Atrás, o el botón PS/Xbox).
- Un paquete más pequeño, 8,6 MB en vez de 10: se quitaron partes de OpenNOW que solo usa un PC.

#### Correcciones
- La imagen ya no se llena de cuadros, cada vez más, mientras un menú o una escena está quieta.
- Un juego podía empezar sin ningún sonido hasta volver a abrir la app.
- Al cambiar el orden, el género o la búsqueda, la biblioteca queda arriba, no a la mitad.

## [1.1.0] - 2026-12-15

### English

#### Added
- Update from the TV: the app opens with what is new and you choose **Update now** or **Later**. No root and no other app needed.
- If a TV doesn't allow that, the app says how to install the new version by hand, with a QR code to it.
- The notes of a new version are shown in the app's language only.

#### Changed
- Covers are downloaded at the size they are shown: about six times smaller, so they appear sooner.
- The covers and screenshots kept on the TV take at most 64 MB.
- Errors say what happened and what to do in one sentence, with fewer buttons.
- The app no longer connects to NVIDIA's notification service, which it didn't use.

#### Fixed
- A short network drop while the library loads no longer ends in an error: the app tries again by itself.

### Español

#### Novedades
- Actualización desde la TV: la app abre con las novedades y eliges **Actualizar ahora** o **Más tarde**. Sin root ni otras apps.
- Si una TV no lo permite, la app explica cómo instalar la versión nueva a mano, con un QR para descargarla.
- Las notas de una versión nueva se muestran solo en el idioma de la app.

#### Cambios
- Las carátulas se descargan al tamaño en que se ven: pesan unas seis veces menos y aparecen antes.
- Las carátulas y capturas guardadas en la TV ocupan como máximo 64 MB.
- Los errores dicen qué pasó y qué hacer en una frase, con menos botones.
- La app ya no se conecta al servicio de notificaciones de NVIDIA, que no usaba.

#### Correcciones
- Un corte breve de red al cargar la biblioteca ya no termina en error: la app lo intenta de nuevo sola.

## [1.0.0] - 2026-12-14

### English

The first release of GFNwebOS.

#### Added
- Spanish (Latin America) interface, with a language choice in Settings that follows the TV's until it is set.
- Game genres and descriptions in the interface's language; games are started in Spanish when they offer it.
- "Who's playing?" account picker: every saved account with its e-mail and provider, and a + to add one.
- The app starts with the account that was used last; choosing another loads its library.
- Sign-in through Digevo and the other regional GeForce NOW operators, besides NVIDIA.
- A server region setting, remembered for each provider, and Steam in Big Picture or desktop mode.
- HDR is requested only for games that have it.
- A mouse driven by the controller or the remote's arrows, for launchers that need a pointer.
- Support for 2019 LG TVs with a Realtek board (k5lp, k3lp), whose app sandbox is repaired at start.
- New app icon and the person button in the library header.
- Releases built and published by GitHub, with the .ipk and its SHA-256.

#### Fixed
- The picture no longer freezes when a game switches between HDR and SDR (Cyberpunk 2077 does while it starts).
- The picture no longer stops after frames whose header looked like video data.
- No picture at all on the k5lp's decoder: the server is asked for at most 4 reference frames.
- The stream keeps the resolution you chose instead of dropping to 540p.
- Stutter every half second over Wi-Fi: Wi-Fi Direct listening is paused during a stream.
- Even frame timing for the TV's decoder when frames arrive unevenly over Wi-Fi.

### Español

La primera versión de GFNwebOS.

#### Novedades
- Interfaz en español (Latinoamérica), con un ajuste de idioma que sigue el de la TV hasta que se elige uno.
- Géneros y descripciones de los juegos en el idioma de la interfaz; los juegos abren en español cuando lo ofrecen.
- Selector "¿Quién va a jugar?": cada cuenta guardada con su correo y proveedor, y un + para agregar otra.
- La app abre con la última cuenta usada; al elegir otra se carga su biblioteca.
- Inicio de sesión con Digevo y los demás operadores regionales de GeForce NOW, además de NVIDIA.
- Ajuste de región del servidor, recordado por proveedor, y Steam en Big Picture o en escritorio.
- El HDR se pide solo para los juegos que lo tienen.
- Un ratón que se mueve con el mando o las flechas del control, para los lanzadores que lo piden.
- Soporte para televisores LG 2019 con placa Realtek (k5lp, k3lp), cuyo sandbox se repara al iniciar.
- Nuevo ícono de la app y el botón de perfil en la cabecera de la biblioteca.
- Versiones compiladas y publicadas por GitHub, con el .ipk y su SHA-256.

#### Correcciones
- La imagen ya no se congela cuando un juego cambia entre HDR y SDR (Cyberpunk 2077 lo hace al iniciar).
- La imagen ya no se detiene tras cuadros cuya cabecera parecía video.
- Sin imagen en el decodificador del k5lp: ahora se piden como máximo 4 cuadros de referencia.
- La transmisión mantiene la resolución elegida en vez de bajar a 540p.
- Tirones cada medio segundo por Wi-Fi: la búsqueda de Wi-Fi Direct se pausa durante el juego.
- Tiempos de cuadro parejos para el decodificador cuando los cuadros llegan desiguales por Wi-Fi.

[Unreleased]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/v1.4.6...HEAD
[1.4.6]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/v1.4.5...v1.4.6
[1.4.5]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/v1.4.2...v1.4.5
[1.4.4]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/96c3417...8c1f2fc
[1.4.3]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/v1.4.2...96c3417
[1.4.2]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/AdmiralJunkie/GFNWebOS-webOS-6/compare/101162c...v1.4.1
[1.4.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/Maurxp/GFNwebOS/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/Maurxp/GFNwebOS/releases/tag/v1.0.0
