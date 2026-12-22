# Changelog

Every release of GFNwebOS, newest first, in English and Spanish. The section of a version is also
its release notes on GitHub and in the app's "New version" window on the TV, so keep each line short.

Todas las versiones de GFNwebOS, de la más reciente a la más antigua, en inglés y español. La sección
de cada versión es también su nota en GitHub y en la ventana "Nueva versión" de la app en la TV, así
que cada línea debe ser corta.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and versions follow
[Semantic Versioning](https://semver.org/). How a release is made: [docs/RELEASING.md](docs/RELEASING.md).

## [Unreleased]

## [1.4.3] - 2026-12-21

### English

#### Added
- 1440p at 120 fps with H.265, on webOS 6 and newer.
- A maximum bitrate of 100 Mbps, on TVs that list it.
- The foot of each screen shows the buttons of your controller, Xbox or PlayStation, or of your remote. Settings, General lets you choose one.
- Hold a direction on a controller to keep moving. LB/RB (L1/R1) jump a page in the library and change section in Settings.
- **Try the vibration** in Settings, Play.

#### Fixed
- Closing the app off screen or during a game no longer crashes.
- Quitting a game from its own menu goes back to your library instead of trying to reconnect.
- The TV gets its picture mode back after a game that ended in HDR.
- A vibration goes to the right motor on PlayStation-type controllers: light ones feel light again.
- Controllers that also act as a keyboard, such as the Xbox Elite Series 2, are recognised.
- If the TV can't show a stream, the app says what to change instead of waiting for ever.
- H.264 is offered up to 1440p: in 4K the server sends only half of each picture. 4K needs H.265 or AV1.
- Correction to 1.4.2: Xbox controllers over Bluetooth do not vibrate on webOS 26. PlayStation-type ones do.

### Español

#### Novedades
- 1440p a 120 fps con H.265, desde webOS 6.
- Bitrate máximo de 100 Mbps, en las TV que lo declaran.
- El pie de cada pantalla muestra los botones de tu mando, Xbox o PlayStation, o de tu control remoto. En Configuración, General puedes elegir uno.
- Deja presionada una dirección en el mando para seguir moviéndote. LB/RB (L1/R1) avanzan una página en la biblioteca y cambian de sección en Configuración.
- **Probar la vibración** en Configuración, Juego.

#### Correcciones
- Cerrar la app en segundo plano o durante una partida ya no la hace fallar.
- Salir de un juego desde su propio menú vuelve a tu biblioteca, en vez de intentar reconectar.
- La TV recupera su modo de imagen después de un juego que terminó en HDR.
- La vibración llega al motor correcto en los mandos tipo PlayStation: las suaves vuelven a sentirse suaves.
- Se reconocen los mandos que también funcionan como teclado, como el Xbox Elite Series 2.
- Si la TV no puede mostrar una transmisión, la app dice qué cambiar en vez de esperar sin fin.
- H.264 se ofrece hasta 1440p: en 4K el servidor envía solo la mitad de cada imagen. 4K necesita H.265 o AV1.
- Corrección sobre la 1.4.2: los mandos de Xbox por Bluetooth no vibran en webOS 26. Los tipo PlayStation sí.

## [1.4.2] - 2026-12-21

### English

#### Added
- Home pauses the game: off screen its sound stops and your controllers work the TV's menus. Back within a minute, you go on playing; after that, the app takes your seat up again without a queue. After 10 minutes away the session closes so it doesn't spend your playtime.
- webOS 26: controllers over Bluetooth vibrate (Xbox and PlayStation-type).

#### Changed
- When the account starts playing on another device, the app says so instead of only "GeForce NOW closed the session".
- The log no longer repeats the same TV messages every second.

#### Fixed
- A vibration no longer keeps going after what caused it: every stop reaches the controller, and is sent twice.
- Controllers no longer vibrate under the in-game menu, in the background or after a game.
- A button no longer stays held or stops answering when the controller loses events: the app reads its state again.

### Español

#### Novedades
- Home pausa el juego: fuera de pantalla se corta su sonido y tus mandos manejan los menús de la TV. Si vuelves antes de un minuto, sigues jugando; después, la app retoma tu lugar sin fila. Tras 10 minutos fuera, la sesión se cierra para no gastar tu tiempo de juego.
- webOS 26: los mandos por Bluetooth vibran (de Xbox y tipo PlayStation).

#### Cambios
- Cuando la cuenta empieza a jugar en otro dispositivo, la app lo dice en vez de solo "GeForce NOW cerró la sesión".
- El registro ya no repite cada segundo los mismos mensajes de la TV.

#### Correcciones
- Una vibración ya no sigue después de lo que la causó: cada orden de parar llega al mando, y se envía dos veces.
- Los mandos ya no vibran bajo el menú del juego, en segundo plano ni después de una partida.
- Un botón ya no queda presionado ni deja de responder cuando el mando pierde eventos: la app vuelve a leer su estado.

## [1.4.1] - 2026-12-19

### English

#### Added
- Settings show each server region's ping, and with Automatic they name the region with the lowest ping at that moment.

#### Changed
- Letters, numbers and symbols typed on the on-screen keyboard reach the game as key presses, so verification code boxes (such as Epic Games') take them. Accents and ñ still go as text.
- The server regions are asked for as the app that plays, and the log notes any region the service lists but the app can't offer.
- A saved region the service no longer offers starts the game with Automatic.

#### Fixed
- webOS 5 and newer: the app reads the video player's messages as those versions number them, for HDR switching, the TV's HDR Game mode and the frames-shown stat.

### Español

#### Novedades
- Ajustes muestra el ping de cada región del servidor, y en Automática dice cuál tiene el menor ping en ese momento.

#### Cambios
- Las letras, números y símbolos del teclado en pantalla llegan al juego como pulsaciones de teclas, así que las casillas de códigos de verificación (como las de Epic Games) los reciben. Las tildes y la ñ siguen yendo como texto.
- Las regiones del servidor se piden como la app que juega, y el registro anota cualquier región que el servicio liste pero la app no pueda ofrecer.
- Una región guardada que el servicio ya no ofrece inicia el juego en Automática.

#### Correcciones
- webOS 5 y posteriores: la app lee los mensajes del reproductor de video como esas versiones los numeran, para el cambio a HDR, el modo Juego HDR de la TV y la estadística de cuadros mostrados.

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

[Unreleased]: https://github.com/Maurxp/GFNwebOS/compare/v1.4.3...HEAD
[1.4.3]: https://github.com/Maurxp/GFNwebOS/compare/v1.4.2...v1.4.3
[1.4.2]: https://github.com/Maurxp/GFNwebOS/compare/v1.4.1...v1.4.2
[1.4.1]: https://github.com/Maurxp/GFNwebOS/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/Maurxp/GFNwebOS/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/Maurxp/GFNwebOS/releases/tag/v1.0.0
