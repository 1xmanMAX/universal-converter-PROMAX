// Prueba la interfaz (app/ui) en Chromium con Playwright, simulando el núcleo de Tauri.
//
//   node app/scripts/probar_ui.js [carpeta-de-capturas]
//
// Comprueba: aviso sin Tauri, detección, botones de destino válidos, conversión por lotes con un
// error, omitidos, vista previa HTML/imagen y validación de páginas; y hace capturas de
// escritorio (1280x800) y teléfono (390x844), en claro y oscuro.
const { chromium } = require('playwright');
const path = require('path');
const fs = require('fs');

const UI = 'file://' + path.resolve(__dirname, '../ui/index.html');
const SALIDA = path.resolve(process.argv[2] || 'capturas-ui');
fs.mkdirSync(SALIDA, { recursive: true });

const PNG_1PX = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

function simulacion() {
  const destinos = {
    pdf: ['docx', 'xlsx', 'pptx', 'html', 'md', 'txt', 'png', 'svg', 'pdf'],
    docx: ['pdf', 'html', 'png', 'svg', 'md', 'txt', 'docx', 'pptx', 'xlsx'],
    xlsx: ['pdf', 'html', 'csv', 'png', 'xlsx', 'md', 'txt'],
  };
  window.__llamadas = [];
  const dec = (s) => decodeURIComponent(s || '');
  window.__TAURI__ = {
    core: {
      async invoke(orden, args, op) {
        const h = (op && op.headers) || {};
        window.__llamadas.push({ orden, nombre: dec(h['x-ucx-nombre']), destino: dec(h['x-ucx-destino']), opciones: h['x-ucx-opciones'] ? JSON.parse(dec(h['x-ucx-opciones'])) : null, ext: args && args.ext });
        await new Promise((r) => setTimeout(r, 30));
        if (orden === 'detectar') {
          const b = args;
          if (b[0] === 0x25 && b[1] === 0x50) return 'pdf';
          if (b[0] === 0x50 && b[1] === 0x4b) return dec(h['x-ucx-nombre']).endsWith('.xlsx') ? 'xlsx' : 'docx';
          if (b[0] === 0x89) return 'png';
          return null;
        }
        if (orden === 'destinos') return destinos[args.ext] || [];
        if (orden === 'convertir') {
          const nombre = dec(h['x-ucx-nombre']);
          if (nombre.startsWith('roto')) throw 'no se pudo leer: tabla de referencias dañada';
          const d = dec(h['x-ucx-destino']);
          await new Promise((r) => setTimeout(r, 200));
          if (d === 'html') return new TextEncoder().encode(`<!doctype html><style>body{font:16px Georgia;padding:24px;background:#fff}h1{color:#5b45e0}</style><h1>${nombre}</h1><p>Hoja convertida con <b>ucx</b>.</p><table border=1 cellpadding=6><tr><th>Partida</th><th>Importe</th></tr><tr><td>Cimientos</td><td>12.400 €</td></tr></table><script>document.body.append('SCRIPT EJECUTADO')<\/script>`).buffer;
          if (d === 'png') {
            const c = document.createElement('canvas'); c.width = 600; c.height = 800;
            const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, 600, 800); g.fillStyle = '#5b45e0'; g.fillRect(40, 40, 520, 60);
            g.fillStyle = '#333'; for (let i = 0; i < 18; i++) g.fillRect(40, 140 + i * 32, 300 + (i * 37) % 220, 12);
            const blob = await new Promise((r) => c.toBlob(r, 'image/png'));
            return await blob.arrayBuffer();
          }
          return new TextEncoder().encode('%PDF-1.7 ' + d).buffer;
        }
        if (orden === 'guardar') return '/home/usuario/Documentos/' + dec(h['x-ucx-nombre']);
        throw 'orden desconocida ' + orden;
      },
    },
  };
}

const archivos = () => [
  { name: 'informe anual ñ.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.7\n' + 'x'.repeat(240000)) },
  { name: 'presupuesto.xlsx', mimeType: 'application/octet-stream', buffer: Buffer.concat([Buffer.from('PK\x03\x04'), Buffer.alloc(52000)]) },
  { name: 'roto.pdf', mimeType: 'application/pdf', buffer: Buffer.from('%PDF-1.4 dañado') },
  { name: 'foto.png', mimeType: 'image/png', buffer: Buffer.from(PNG_1PX, 'base64') },
  { name: 'desconocido.bin', mimeType: 'application/octet-stream', buffer: Buffer.from([1, 2, 3, 4]) },
];

function afirmar(c, m) { if (!c) { throw new Error('FALLO: ' + m); } console.log('ok -', m); }

(async () => {
  const nav = await chromium.launch();
  const errores = [];

  // 1) Sin Tauri: aviso visible y nada que convertir.
  {
    const p = await nav.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
    p.on('pageerror', (e) => errores.push(e.message));
    await p.goto(UI);
    afirmar(await p.isVisible('#aviso-sin-tauri'), 'sin Tauri se ve el aviso');
    await p.setInputFiles('#entrada', archivos().slice(0, 1));
    await p.waitForSelector('.archivo.sin-nucleo');
    afirmar(await p.isDisabled('#convertir'), 'sin Tauri no se puede convertir');
    await p.screenshot({ path: path.join(SALIDA, 'sin-tauri.png') });
    await p.close();
  }

  for (const [nombre, vista, esquema] of [['escritorio', { width: 1280, height: 800 }, 'light'], ['telefono', { width: 390, height: 844 }, 'light'], ['escritorio-oscuro', { width: 1280, height: 800 }, 'dark'], ['telefono-oscuro', { width: 390, height: 844 }, 'dark']]) {
    const ctx = await nav.newContext({ viewport: vista, deviceScaleFactor: 1, colorScheme: esquema, isMobile: vista.width < 500, hasTouch: vista.width < 500 });
    await ctx.addInitScript(simulacion);
    const p = await ctx.newPage();
    p.on('pageerror', (e) => errores.push(e.message));
    p.on('console', (m) => { if (m.type() === 'error' && !m.text().includes('sandboxed')) errores.push(m.text()); });
    await p.goto(UI);
    afirmar(!(await p.isVisible('#aviso-sin-tauri')), `${nombre}: con Tauri no hay aviso`);
    await p.screenshot({ path: path.join(SALIDA, `${nombre}-vacio.png`) });

    await p.setInputFiles('#entrada', archivos());
    await p.waitForFunction(() => !window.ucxUi.estado.archivos.some((a) => a.fase === 'detectando'));
    const chips = await p.$$eval('.archivo .chip.formato', (n) => n.map((x) => x.textContent));
    afirmar(JSON.stringify(chips) === JSON.stringify(['PDF', 'Excel', 'PDF', 'PNG']), `${nombre}: formatos detectados ${chips}`);
    afirmar(await p.isVisible('.archivo.error >> text=No se reconoce'), `${nombre}: el desconocido da error`);
    const botones = await p.$$eval('#destinos .destino', (n) => n.map((x) => x.dataset.destino));
    afirmar(botones.includes('docx') && botones.includes('csv') && !botones.includes('epub'), `${nombre}: solo destinos válidos (${botones.join(',')})`);
    afirmar((await p.textContent('#destinos [data-destino="docx"]')).includes('2/3'), `${nombre}: Word vale para 2 de 3`);

    // Páginas mal escritas.
    await p.click('#destinos [data-destino="html"]');
    await p.fill('#paginas', '3-1');
    await p.click('#convertir');
    afirmar(await p.isVisible('#error-opciones'), `${nombre}: páginas inválidas avisan`);
    await p.fill('#paginas', '1-2, 4');

    // Word exacto: va en las opciones.
    await p.click('#destinos [data-destino="docx"]');
    afirmar(await p.isVisible('#op-word'), `${nombre}: opciones de Word visibles para docx`);
    await p.click('#op-word [data-modo="exacto"]');
    await p.fill('#contrasena', 'secreta');
    if (nombre === 'telefono' || nombre === 'escritorio') await p.screenshot({ path: path.join(SALIDA, `${nombre}-cargado.png`), fullPage: true });
    await p.click('#convertir');
    await p.waitForFunction(() => !window.ucxUi.estado.archivos.some((a) => a.fase === 'convirtiendo'));
    const llamada = await p.evaluate(() => window.__llamadas.find((l) => l.orden === 'convertir' && l.nombre.startsWith('informe')));
    afirmar(llamada && llamada.destino === 'docx' && llamada.opciones.modo_docx === 'exacto' && llamada.opciones.contrasena === 'secreta' && JSON.stringify(llamada.opciones.paginas) === '[1,2,4]', `${nombre}: opciones enviadas ${JSON.stringify(llamada && llamada.opciones)}`);
    afirmar(llamada.nombre === 'informe anual ñ.pdf', `${nombre}: el nombre con ñ llega intacto`);
    afirmar((await p.$$('.archivo.omitido')).length === 1 && await p.isVisible('.archivo.error >> text=Todavía no hay conversiones desde PNG'), `${nombre}: el Excel se omite (no va a Word) y la imagen conserva su motivo`);
    afirmar(await p.isVisible('.archivo.error >> text=tabla de referencias'), `${nombre}: el PDF roto muestra el error del núcleo`);
    afirmar((await p.$$('.archivo.hecho')).length === 1, `${nombre}: 1 convertido`);
    afirmar(!(await p.isVisible('#guardar-todo')), `${nombre}: con un solo resultado no hay Guardar todo`);

    // A HTML y vista previa sin scripts.
    await p.click('#destinos [data-destino="html"]');
    await p.click('#convertir');
    await p.waitForFunction(() => !window.ucxUi.estado.archivos.some((a) => a.fase === 'convirtiendo'));
    afirmar(await p.isVisible('#guardar-todo'), `${nombre}: con 2 resultados aparece Guardar todo`);
    await p.click('.archivo.hecho >> nth=0 >> button:text-is("Ver")');
    const marco = p.frameLocator('#vista-cuerpo iframe');
    afirmar((await marco.locator('h1').textContent()) === 'informe anual ñ.pdf', `${nombre}: vista previa HTML`);
    afirmar(!(await marco.locator('body').innerText()).includes('SCRIPT EJECUTADO'), `${nombre}: el HTML previsualizado no ejecuta scripts`);
    await p.screenshot({ path: path.join(SALIDA, `${nombre}-html.png`) });
    if (vista.width < 500) {
      await p.click('#vista-cerrar');
      afirmar(!(await p.isVisible('#vista')), `${nombre}: la vista se cierra en el teléfono`);
    }

    // A PNG y vista de imagen.
    await p.click('#destinos [data-destino="png"]');
    afirmar(await p.isVisible('#op-ppp'), `${nombre}: resolución visible para PNG`);
    await p.click('#convertir');
    await p.waitForFunction(() => !window.ucxUi.estado.archivos.some((a) => a.fase === 'convirtiendo'));
    await p.click('.archivo.hecho >> nth=0 >> button:text-is("Ver")');
    await p.waitForSelector('#vista-cuerpo img');
    await p.waitForFunction(() => document.querySelector('#vista-cuerpo img').naturalWidth === 600);
    await p.screenshot({ path: path.join(SALIDA, `${nombre}-png.png`) });
    if (vista.width < 500) await p.click('#vista-cerrar');

    // Guardar.
    await p.click('.archivo.hecho >> nth=0 >> button:text-is("Guardar…")');
    await p.waitForSelector('text=Guardado en /home/usuario/Documentos/informe anual ñ.png');
    afirmar(true, `${nombre}: guardar llama al diálogo y muestra la ruta`);

    // Desborde horizontal.
    const ancho = await p.evaluate(() => document.documentElement.scrollWidth);
    afirmar(ancho <= vista.width, `${nombre}: sin desplazamiento horizontal (${ancho}px)`);
    await p.screenshot({ path: path.join(SALIDA, `${nombre}-final.png`), fullPage: vista.width < 500 });
    await ctx.close();
  }
  await nav.close();
  if (errores.length) { console.error('Errores en la página:', errores); process.exit(1); }
  console.log('Todo bien. Capturas en', SALIDA);
})().catch((e) => { console.error(e); process.exit(1); });
