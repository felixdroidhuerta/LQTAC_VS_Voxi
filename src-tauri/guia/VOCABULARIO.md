# Vocabulario de Voxi

Traduce lo que dice la gente a las palabras que entienden el programa y el modelo. Se aplica solo a la petición, nunca al texto que se va a leer (lo que va después de los dos puntos o entre comillas) ni a los nombres de archivo.

Lo del apartado «Generar voz» solo se aplica cuando hay un texto que leer.

Cada línea es `lo que se dice, otra forma, otra más → lo que se entiende`. Se busca por palabras enteras, sin mirar mayúsculas ni tildes, y gana la expresión más larga. Las expresiones propias se añaden en `data/voxi/VOCABULARIO.md`, con el mismo formato, y mandan sobre estas.

## Generar voz
- que me lea, que me lo lea, que lo lea, que la lea, que lea, léeme esto, léeme, léelo, lee esto, lee, leer → genera
- que diga, que me diga, diciendo, di esto, di, dime esto, diga, diciéndome → genera
- que hable, que suene la voz de, quiero oír a, quiero oír, quiero escuchar a, quiero escuchar, necesito oír, necesito escuchar, quiero oírlo, hazme oír → genera con
- narra, nárrame, narrar, locuta, locútame, locución de, pronuncia, recita, haz un audio, hazme un audio, haz una prueba, hazme una prueba, crea un audio, créame un audio, genérame, generar, graba, grábame, grabar, pásame a voz, pásalo a voz, pasa a voz, convierte a voz, ponle voz a → genera
- más despacio, despacito, más lento, más lenta, lentamente, con calma, sin prisa, pausado, pausada → más despacio
- más deprisa, rapidito, rapidita, bien rápido, más rápido, más rápida, rápido, rápida, deprisa, a toda prisa, ligero → más rápido

## Editar un audio
- bajos, subgraves, sonidos graves, frecuencias graves, frecuencias bajas → graves
- sonidos agudos, frecuencias agudas, frecuencias altas, chirridos → agudos
- frecuencias medias, sonidos medios → medios
- cárgate, fuera, quítale, quítame, elimina, elimínale, borra, bórrale, suprime, recorta, recórtale, corta, córtale, le sobran, sobran, me sobran, le sobra, sobra, no quiero → quita
- quédate solo con, quédate con, déjame solo, deja solo, conserva solo, solo quiero, solo necesito, solo me interesa, me interesa solo, me quedo con, guarda solo, guarda únicamente, guarda solamente, conserva, quiero únicamente, solamente quiero → quita todo salvo
- los segundos iniciales de, del comienzo, del inicio, al comienzo, al inicio, al principio, del arranque → del principio
- por delante, de delante → del principio
- entre poco a poco, entre suave, entre suavemente, entre bajito, empiece poco a poco, empiece suave, empiece suavemente, empiece bajito, empiece flojito, aparezca poco a poco, fade de entrada, fade inicial, aparición progresiva, fade in, fundido inicial, fundido al empezar, que empiece suave y vaya subiendo, que empiece bajito y vaya subiendo, que empiece flojito y vaya subiendo, que empiece poco a poco, que empiece suave, que entre poco a poco, que entre suave, que aparezca poco a poco, que vaya apareciendo, que vaya entrando → pon fundido de entrada
- salga poco a poco, salga suave, salga suavemente, termine poco a poco, termine suave, termine suavemente, acabe poco a poco, acabe suave, acabe suavemente, fade de salida, fade final, desaparición progresiva, fade out, fundido al terminar, fundido de cierre, que se apague poco a poco, que se vaya apagando, que se apague, que se desvanezca, se desvanezca, se vaya apagando, se apague, se vaya perdiendo, que vaya bajando poco a poco, que vaya bajando, que termine suave, que termine poco a poco, que acabe suave, que acabe poco a poco, que se pierda, desvanécelo → pon fundido de salida
- fades → fundidos
- fade → fundido
- crossfade, fundido cruzado, fundido encadenado, encadenándolos, encadenados, encadenado, transición suave → fundido entre ellos
- normalízalo, normalízame, normaliza el sonido, normaliza el audio, normaliza → normaliza
- suenen igual de fuerte, suenen igual de alto, suenen igual, suenen todos igual, suenen al mismo volumen, se oigan igual, se oigan igual de fuerte, prepara el volumen, adapta el volumen, que no se note el cambio de volumen, que no se noten los cambios de volumen, que no se note la diferencia de volumen, que no haya diferencia de volumen, que no haya diferencias de volumen, iguálalos de volumen, iguala el sonido, que suenen igual de fuerte, que suenen igual de alto, que suenen al mismo volumen, que suenen todos igual, ponlos al mismo volumen, déjalos al mismo volumen, que tengan el mismo volumen, con el mismo volumen → iguala el volumen
- que unas partes suenan más que otras, porque unas partes suenan más que otras, que unas partes se oyen más que otras, que hay partes que casi no se oyen, equilibra el volumen, compensa el volumen, que no haya cambios de volumen, sin altibajos → nivela
- espacios muertos, silencios muertos, huecos en blanco, espacios en blanco, espacios vacíos, tiempos muertos, partes sin voz, partes vacías, ratos en silencio, trozos en silencio, pausas, huecos → silencios
- hueco en blanco, espacio en blanco, tiempo muerto, pausa, hueco → silencio
- limpia los silencios, limpia las pausas, limpia los huecos, límpiale los silencios, que no haya silencios, que no tenga silencios, límpialo de silencios → quita los silencios
- acorta los silencios, acorta las pausas, acorta los huecos, reduce las pausas, reduce los silencios, que las pausas sean más cortas → baja los silencios
- por detrás, de detrás → del final
- limítalo a, acórtalo a, redúcelo a, recórtalo a, que no pase de, que no dure más de → que dure
- al final, del cierre, de la cola, del fin → del final
- emisora antigua, emisora, transistor, llamada de teléfono, llamada, por teléfono, teléfono, telefónica, telefónico, walkie, megáfono, altavoz viejo → efecto radio
- eco, con eco, reverberación, cueva, catedral, iglesia, montaña, retumbe → efecto eco
- robótica, robótico, robot, androide, máquina → efecto robot
- videojuego antiguo, videojuego, consola antigua, pixelado, bitcrusher → efecto bitcrusher
- cálida, cálido, más calidez, más cercana, acogedora → efecto cálida
- que se entienda mejor la voz, que se entienda mejor, que se entienda la voz, que la voz se entienda mejor, más claridad, voz más clara, voz más nítida → sube la banda de 3000 Hz 4 dB y baja la banda de 170 Hz 3 dB
- más cuerpo, más peso, más profundidad → sube los graves 4 dB
- que suene como una, que suene como un, que suene como, que suene a, que parezca una, que parezca un, que parezca, métele, échale, dale, ponle, ponlo con, aplícale → pon
- sube el volumen, súbele el volumen, súbeme el volumen, aumenta el volumen, dale volumen, dale más volumen, súbele, súbelo, súbeselo, sube, aumenta, casi no se oye, casi no se escucha, no se oye, no se escucha, se oye poco, se oye muy bajo, está bajito, está bajita, muy flojo, de flojo, está flojo, se oye flojo, se escucha flojo, está muy bajo, está bajo, más alto, más fuerte, más volumen → sube el volumen
- baja el volumen, bájale el volumen, bájame el volumen, reduce el volumen, quítale volumen, bájale, bájalo, baja, reduce, está muy alto, está muy fuerte, está alto, suena muy fuerte, atruena, más bajo, más flojo, menos volumen → baja el volumen

- súbele el tono, sube el tono → sube el tono
- bájale el tono, baja el tono → baja el tono
- súbele la velocidad, sube la velocidad → sube la velocidad
- bájale la velocidad, baja la velocidad → baja la velocidad

## Dividir y unir
- pártelo, párteme, parte el audio, parte este audio, parte esto, divídelo, divídeme, sepáralo, separa, trocéalo, trocea, haz trozos, trínchalo, córtalo en, córtalo por, corta el audio en, corta el audio por, corta en, corta por → divide
- fragmentos, pedazos, cachos, secciones, segmentos → trozos
- a la mitad, por la mitad, por el medio, por en medio, en mitades, en dos mitades, en dos partes iguales → por la mitad
- pon primero, pon antes → une primero
- junta, júntalos, júntame, únelos, úneme, unir, pega, pégalos, empalma, concatena, encadena → une
- mézclalos, mézclame, superpón, a la vez, al mismo tiempo, por encima, de fondo → mezcla

## Convertir y transcribir
- me lo das en, dámelo en, me lo pasas a, que quede en, pásalo a, pásamelo a, pasa a, me lo dejas en, déjamelo en, déjalo en, guárdamelo en, guárdalo en, lo quiero en, lo necesito en, necesito esto en, quiero esto en, exporta a, expórtalo a, ponlo en, conviértelo a, conviértelo en, conviértemelo a, sácalo en → convierte a
- pásame a texto, pásalo a texto, pasa a texto, a texto, por escrito, escribe lo que dicen, escribe lo que dice, escribe lo que se oye, escribe lo que se dice, saca la transcripción, saca el texto, sácame el texto, transcríbeme, transcríbelo, transcripción, qué dicen, qué dice → transcribe

## Consultas
- qué volumen tiene, a qué volumen está, a qué volumen suena, cuántos lufs tiene, a cuántos lufs está, cuántos lufs hay, qué nivel tiene, cómo está de volumen → qué volumen tiene
- cuántos silencios hay, cuántos silencios tiene, cuántas pausas hay, cuántas pausas tiene, hay silencios, tiene silencios, tiene pausas → cuántos silencios hay
- cuánto dura, me dices la duración, me dices cuánto dura, sabes cuánto dura, cuál es la duración, la duración de este audio, cuánto tiempo dura, de cuánto es, qué duración tiene, cuántos minutos tiene, cuántos minutos dura, cuántos segundos tiene, cuántos segundos dura, cómo de largo es, dime la duración → cuánto dura
- mis proyectos, proyectos tengo guardados, proyectos hay guardados, proyectos tengo, proyectos hay, lista de proyectos, proyectos guardados → proyectos guardados
