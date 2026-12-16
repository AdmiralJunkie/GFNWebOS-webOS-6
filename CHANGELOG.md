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

#### Changed
- GFNwebOS has its own logo, sharp on the TV's home screen.
- When packets are lost, the picture recovers sooner: the app no longer waits for copies the server doesn't send.
- A smaller package, 8.6 MB instead of 10: parts of OpenNOW only a PC uses are gone.

#### Fixed
- Changing the order, the genre or the search leaves the library at the top, not halfway down.

### Español

#### Cambios
- GFNwebOS tiene su propio logo, nítido en la pantalla de inicio de la TV.
- Si se pierden paquetes, la imagen se recupera antes: la app ya no espera copias que el servidor no envía.
- Un paquete más pequeño, 8,6 MB en vez de 10: se quitaron partes de OpenNOW que solo usa un PC.

#### Correcciones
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

[Unreleased]: https://github.com/Maurxp/GFNwebOS/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/Maurxp/GFNwebOS/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/Maurxp/GFNwebOS/releases/tag/v1.0.0
