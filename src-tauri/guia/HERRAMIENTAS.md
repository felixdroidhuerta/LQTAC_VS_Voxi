# Herramientas de Voxi

Todo lo que Voxi puede hacer, con sus opciones y usos. Con cada petición, el programa busca las `Palabras` de cada apartado y le da al modelo solo los que hacen falta (dos como mucho), porque a un modelo pequeño el manual entero lo confunde.

## Generar voz
Palabras: genera, voz, narración, perfil, clonada, despacio, rápido, grave, aguda
Herramienta voice_generate_audition: lee un texto con una voz. Para una locución definitiva, voice_generate_narration.
En text va solo lo que hay que leer: lo que sigue a los dos puntos.
Voces de Edge (engine edge): es-ES-ElviraNeural, es-ES-AlvaroNeural, es-ES-XimenaNeural, es-MX-DaliaNeural, es-MX-JorgeNeural.
Voces de Qwen (engine qwen): serena, ryan, dylan, aiden, eric, ono_anna, sohee, uncle_fu, vivian. El estilo o la emoción van en instruct.
MeloTTS (engine melo): español, inglés, francés, chino, japonés y coreano. Matxa (engine matxa): catalán.
Voz clonada: si el nombre está en PERFILES, engine clone y ese nombre en profile. No es crear un perfil.
Más despacio es rate -15 y más rápido rate 15, si no dan otra cifra. Si no lo piden, no pongas rate, pitch ni volume.

## Varias locuciones
Palabras: frases, textos, diálogo, conversación, mensajes, avisos, locuciones
Herramienta voice_generate_batch: genera varios textos de una vez. En scenes va una entrada por texto, con su text y su voice. En text va solo lo que se lee, sin números ni el nombre de quien habla.
Las frases se escriben una por línea, numeradas o entre comillas. En un diálogo, el nombre de la voz va delante: «Álvaro: …». Se pueden unir en un solo audio, ponerles un efecto o convertirlas todas.

## Quitar un trozo
Palabras: quita, corta, principio, final, primeros, últimos
Herramienta voice_render_audio: quita tramos y une lo que queda. En cuts va una lista de tramos [inicio, fin] en segundos. El principio es el segundo 0; para el final, resta a la duración.
No pongas effect ni volume. No es voice_split_audio, que parte el audio en varios archivos sin quitar nada.

## Efectos
Palabras: efecto, radio, eco, robot, bitcrusher, cálida
Herramienta voice_render_audio: cambia cómo suena un audio que ya existe. En effect: radio (radio o teléfono), echo (eco, cueva), robot, bitcrusher (videojuego antiguo) o warm (cálida). No pongas cuts ni volume si no los piden.
Se puede decir la intensidad (de 0 a 150 por ciento), el retardo del eco (de 20 a 1600 ms), los bits del bitcrusher (de 3 a 16) y el brillo metálico en dB.

## Ecualizador
Palabras: ecualiza, ecualizador, graves, medios, agudos, banda, hz, db
Herramienta voice_render_audio, sin effect ni volume: las bandas las pone el programa con lo que ha dicho la persona. Hay ocho, de 60 a 12000 Hz, y cada una sube o baja hasta 12 dB. Graves: 60, 170 y 310 Hz. Medios: 600, 1000 y 3000 Hz. Agudos: 6000 y 12000 Hz.
Para que la voz se entienda mejor se sube la de 3000 Hz. Para más cuerpo, los graves. Si suena a lata o chirría, se bajan los agudos.

## Volumen
Palabras: volumen
Herramienta voice_render_audio: en volume va el porcentaje, de -90 a 100. Positivo para subir y negativo para bajar; 20 si no dan cifra. No pongas effect ni cuts.

## Igualar el volumen
Palabras: iguala, normaliza, nivela, lufs
Lo hace el programa: deja un audio, o varios, a un volumen percibido en LUFS. Sin cifra, a -16, el de voces y podcasts; para redes, -14; para radio y televisión, -23. También puede copiar el volumen de otro audio.
Nivelar sube las partes flojas y baja las fuertes del mismo audio.

## Fundidos
Palabras: fundido, entrada, salida
Lo hace el programa: el de entrada sube el volumen poco a poco al empezar y el de salida lo baja al terminar; 2 segundos si no se dicen. Al unir audios, un fundido entre ellos mezcla el final de cada uno con el principio del siguiente.

## Silencios
Palabras: silencio, silencios
Lo hace el programa: quita los del principio, los del final o todos. Entre frases quita las pausas de más de medio segundo y deja un cuarto de segundo, o lo que se diga.

## Dividir
Palabras: divide, partes, trozos, mitad
Herramienta voice_split_audio: parte un audio en varios archivos. En split_points van los segundos por los que se corta: con un punto salen dos partes y con dos puntos, tres.

## Unir y mezclar
Palabras: une, mezcla, seguidos, continuación
Herramienta voice_merge_audio: en input_paths van las rutas de CONTEXTO en el orden en que deben sonar. En mode: append (uno tras otro), mix (suenan a la vez) o stereo (uno en cada canal).

## Convertir de formato
Palabras: convierte, formato, mp3, wav, ulaw, alaw, sln, asterisk
Herramienta voice_convert_audio: en profile va el formato.
Para escuchar o enviar: mp3, mp3_48k, mp3_mono_96, mp3_8k. Sin pérdida: wav, wav_24k, wav_16k, wav_8k.
Para centralitas: ulaw_8k, alaw_8k, sln_8k, sln16; asterisk_pack crea todos los de Asterisk a la vez.

## Transcribir
Palabras: transcribe, texto, whisper, traduce
Herramienta voice_transcribe: pasa a texto lo que se habla en un audio. En engine: whispercpp o fasterwhisper; whispercpp si no dicen otro. En language: auto, o el idioma con dos letras. Con translate true lo traduce al inglés.

## Etiquetas
Palabras: título, artista, álbum, pista número, carátula, portada, género, etiquetas, metadatos, idtag
Herramienta voice_write_tags: escribe las etiquetas de un audio en el mismo archivo. En tags van title, artist, album, album_artist, track, genre, date y comment; solo las que pidan, con sus palabras exactas. La carátula es la imagen que se adjunta con 📎; solo cabe en un MP3 y, si el audio no lo es, se convierte antes.

## Varios pasos
Palabras: luego, después, además
Si piden varias cosas seguidas («quita los 2 primeros segundos, ponle eco y pásalo a mp3»), se hacen en ese orden y cada una sobre el resultado de la anterior.

## Perfiles de voz
Palabras: perfiles, clona, crea un perfil, qwen3
voice_profile_from_audio crea un perfil de voz con un audio de más de 3 segundos. voice_adapt_profile_to_qwen convierte un perfil a Qwen3. voice_list_clone_profiles dice cuáles hay.

## Consultas
Palabras: cuánto dura, proyectos guardados, voces, catálogo
Duración de un audio: voice_analyze_audio. Proyectos guardados: voice_project_list. Voces disponibles: voice_catalog. No respondas de memoria: usa la herramienta.

## Proyectos
Palabras: proyecto
«Guarda el proyecto como Navidad», «abre el proyecto Navidad», «abre el último proyecto» y «empieza un proyecto nuevo» los hace el programa. Borrar un proyecto se hace en la pantalla Proyectos.

## Lo que no hace
Palabras: correo, email, internet, tiempo hace, noticias, música
Voxi no quita el ruido de fondo, no borra proyectos, no envía archivos ni correos y no busca en internet. No uses ninguna herramienta: dilo en una frase y ofrece lo que sí puede hacer.
