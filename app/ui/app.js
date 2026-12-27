// Universal Converter PROMAX — lógica de la interfaz (sin marcos ni compilación).
//
// Habla con el núcleo Rust por las órdenes de Tauri (`app/src-tauri/src/lib.rs`). Sin Tauri
// (abierta en un navegador) muestra un aviso y no convierte.
'use strict';

(() => {
  const $ = (s, r = document) => r.querySelector(s);

  // ---------------------------------------------------------------- Puente con el núcleo
  const tauri = window.__TAURI__ && window.__TAURI__.core && typeof window.__TAURI__.core.invoke === 'function'
    ? window.__TAURI__ : null;

  const cab = (s) => encodeURIComponent(s ?? '');
  const comoBytes = (r) => r instanceof Uint8Array ? r
    : r instanceof ArrayBuffer ? new Uint8Array(r)
    : Array.isArray(r) ? Uint8Array.from(r)
    : new Uint8Array(0);

  const nucleo = {
    disponible: !!tauri,
    async detectar(nombre, bytes) {
      return tauri.core.invoke('detectar', bytes, { headers: { 'x-ucx-nombre': cab(nombre) } });
    },
    async destinos(ext) {
      return tauri.core.invoke('destinos', { ext });
    },
    async convertir(nombre, bytes, destino, opciones) {
      const r = await tauri.core.invoke('convertir', bytes, {
        headers: {
          'x-ucx-nombre': cab(nombre),
          'x-ucx-destino': cab(destino),
          'x-ucx-opciones': cab(JSON.stringify(opciones)),
        },
      });
      return comoBytes(r);
    },
    async guardar(nombre, bytes) {
      return tauri.core.invoke('guardar', bytes, { headers: { 'x-ucx-nombre': cab(nombre) } });
    },
  };

  // iPadOS se presenta como un Mac: se distingue por la pantalla táctil.
  const esIOS = /iPhone|iPad|iPod/.test(navigator.userAgent)
    || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
  const esMovil = esIOS || /Android/.test(navigator.userAgent);
  document.documentElement.classList.toggle('movil', esMovil);

  // ---------------------------------------------------------------- Formatos
  const NOMBRES = {
    pdf: 'PDF', docx: 'Word', xlsx: 'Excel', pptx: 'PowerPoint', xls: 'Excel 97', doc: 'Word 97',
    ppt: 'PowerPoint 97', html: 'HTML', md: 'Markdown', txt: 'Texto', csv: 'CSV', json: 'JSON',
    png: 'PNG', jpg: 'JPEG', gif: 'GIF', webp: 'WebP', bmp: 'BMP', tiff: 'TIFF', svg: 'SVG',
    odt: 'ODT', ods: 'ODS', odp: 'ODP', epub: 'EPUB', rtf: 'RTF', mpp: 'Project', mpx: 'MPX',
    xml: 'Project XML', xer: 'Primavera', bc3: 'BC3', pixpin: 'PixPin', excalidraw: 'Excalidraw',
  };
  const MIME = {
    pdf: 'application/pdf', html: 'text/html', md: 'text/markdown', txt: 'text/plain', csv: 'text/csv',
    json: 'application/json', svg: 'image/svg+xml', png: 'image/png', jpg: 'image/jpeg', gif: 'image/gif',
    webp: 'image/webp', bmp: 'image/bmp', tiff: 'image/tiff', zip: 'application/zip',
    docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
    pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
  };
  const CONTENEDORES_ZIP = new Set(['docx', 'xlsx', 'pptx', 'odt', 'ods', 'odp', 'epub', 'pixpin']);
  const nombreDe = (ext) => NOMBRES[ext] || (ext || '?').toUpperCase();

  const tamano = (n) => n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KB` : `${(n / 1048576).toFixed(1)} MB`;
  const base = (nombre) => nombre.replace(/\.[^./\\]+$/, '') || 'resultado';
  const extDeNombre = (nombre) => (/\.([^./\\]+)$/.exec(nombre) || [])[1]?.toLowerCase() || '';

  /** Nombre y tipo del resultado; si el núcleo devuelve un ZIP (varias páginas), se dice. */
  function describirSalida(nombre, destino, bytes) {
    const esZip = bytes.length > 3 && bytes[0] === 0x50 && bytes[1] === 0x4b && bytes[2] === 3 && bytes[3] === 4;
    const ext = esZip && !CONTENEDORES_ZIP.has(destino) ? 'zip' : destino;
    return { nombre: `${base(nombre)}.${ext}`, ext, mime: MIME[ext] || 'application/octet-stream' };
  }

  /** "1-3, 5" → [1,2,3,5]; lanza con un mensaje claro si no vale. */
  function leerPaginas(texto) {
    const out = [];
    for (const parte of texto.split(/[,;]/).map((s) => s.trim()).filter(Boolean)) {
      const m = /^(\d+)\s*(?:-\s*(\d+))?$/.exec(parte);
      if (!m) throw new Error(`Páginas: «${parte}» no es un número ni un intervalo (p. ej. 1-3, 5).`);
      const a = +m[1], b = m[2] ? +m[2] : a;
      if (a < 1 || b < a) throw new Error(`Páginas: el intervalo «${parte}» no es válido.`);
      if (b - a > 100000) throw new Error(`Páginas: el intervalo «${parte}» es demasiado grande.`);
      for (let i = a; i <= b; i++) out.push(i);
    }
    return out;
  }

  // ---------------------------------------------------------------- Estado
  const estado = {
    archivos: [], // {id, archivo, nombre, tam, bytes, formato, destinos, fase, error, salida}
    destino: null,
    modoDocx: 'flujo',
    htmlExacto: true,
    siguienteId: 1,
    vistaUrl: null,
  };

  // ---------------------------------------------------------------- Tema
  const TEMAS = ['auto', 'light', 'dark'];
  const NOMBRE_TEMA = { auto: 'automático', light: 'claro', dark: 'oscuro' };
  function aplicarTema(t) {
    if (t === 'auto') document.documentElement.removeAttribute('data-theme');
    else document.documentElement.setAttribute('data-theme', t);
    $('#tema').title = `Tema: ${NOMBRE_TEMA[t]}`;
    try { localStorage.setItem('ucx-tema', t); } catch { /* sin almacenamiento */ }
  }
  let tema = 'auto';
  try { tema = TEMAS.includes(localStorage.getItem('ucx-tema')) ? localStorage.getItem('ucx-tema') : 'auto'; } catch { /* nada */ }
  aplicarTema(tema);
  $('#tema').addEventListener('click', () => {
    tema = TEMAS[(TEMAS.indexOf(tema) + 1) % TEMAS.length];
    aplicarTema(tema);
  });

  // ---------------------------------------------------------------- Entrada de archivos
  const zona = $('#zona');
  const entrada = $('#entrada');
  entrada.addEventListener('change', () => { agregar([...entrada.files]); entrada.value = ''; });
  zona.addEventListener('keydown', (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); entrada.click(); } });
  ['dragenter', 'dragover'].forEach((t) => zona.addEventListener(t, (e) => { e.preventDefault(); zona.classList.add('encima'); }));
  ['dragleave', 'dragend'].forEach((t) => zona.addEventListener(t, () => zona.classList.remove('encima')));
  zona.addEventListener('drop', (e) => {
    e.preventDefault();
    zona.classList.remove('encima');
    agregar([...(e.dataTransfer?.files || [])]);
  });
  // Que soltar fuera de la zona no navegue al archivo.
  window.addEventListener('dragover', (e) => e.preventDefault());
  window.addEventListener('drop', (e) => { if (!zona.contains(e.target)) { e.preventDefault(); agregar([...(e.dataTransfer?.files || [])]); } });

  async function agregar(lista) {
    const nuevos = lista.filter((f) => f && f.size !== undefined).map((archivo) => ({
      id: estado.siguienteId++, archivo, nombre: archivo.name || 'archivo', tam: archivo.size,
      bytes: null, formato: null, destinos: [], fase: 'detectando', error: null, salida: null,
    }));
    if (!nuevos.length) return;
    estado.archivos.push(...nuevos);
    pintar();
    await Promise.all(nuevos.map(detectarUno));
    pintar();
  }

  async function detectarUno(a) {
    try {
      a.bytes = new Uint8Array(await a.archivo.arrayBuffer());
      if (!nucleo.disponible) {
        a.formato = extDeNombre(a.nombre) || null;
        a.fase = 'sin-nucleo';
        return;
      }
      a.formato = await nucleo.detectar(a.nombre, a.bytes);
      if (!a.formato) {
        a.fase = 'error';
        a.error = 'No se reconoce el formato de este archivo.';
        return;
      }
      a.destinos = await nucleo.destinos(a.formato);
      a.fase = a.destinos.length ? 'listo' : 'error';
      if (!a.destinos.length) a.error = `Todavía no hay conversiones desde ${nombreDe(a.formato)}.`;
    } catch (e) {
      a.fase = 'error';
      a.error = mensaje(e);
    }
  }

  const mensaje = (e) => (typeof e === 'string' ? e : e?.message || String(e));

  // ---------------------------------------------------------------- Destinos y opciones
  function destinosPosibles() {
    const cuenta = new Map();
    const orden = [];
    for (const a of estado.archivos) {
      for (const d of a.destinos) {
        if (!cuenta.has(d)) { cuenta.set(d, 0); orden.push(d); }
        cuenta.set(d, cuenta.get(d) + 1);
      }
    }
    return { orden, cuenta, total: estado.archivos.filter((a) => a.destinos.length).length };
  }

  function pintarDestinos() {
    const { orden, cuenta, total } = destinosPosibles();
    const panel = $('#panel-destino');
    panel.hidden = estado.archivos.length === 0;
    if (estado.destino && !cuenta.has(estado.destino)) estado.destino = null;
    if (!estado.destino && orden.length) estado.destino = orden[0];

    const cont = $('#destinos');
    cont.replaceChildren(...orden.map((d) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'destino';
      b.setAttribute('role', 'radio');
      b.setAttribute('aria-checked', String(d === estado.destino));
      b.dataset.destino = d;
      b.append(nombreDe(d));
      if (cuenta.get(d) < total) {
        const s = document.createElement('span');
        s.className = 'cuenta';
        s.textContent = `${cuenta.get(d)}/${total}`;
        b.append(s);
      }
      b.title = `.${d}`;
      return b;
    }));
    if (!orden.length) {
      const p = document.createElement('p');
      p.className = 'nota';
      p.style.margin = '0';
      p.textContent = nucleo.disponible
        ? (estado.archivos.some((a) => a.fase === 'detectando') ? 'Analizando…' : 'Ninguno de estos archivos se puede convertir todavía.')
        : 'Los destinos aparecen al abrir la interfaz desde la app.';
      cont.append(p);
    }

    const nota = $('#nota-destino');
    const omitidos = estado.destino ? total - cuenta.get(estado.destino) : 0;
    nota.hidden = !omitidos;
    nota.textContent = omitidos ? `${omitidos} archivo(s) no se pueden convertir a ${nombreDe(estado.destino)} y se omitirán.` : '';

    $('#op-word').hidden = estado.destino !== 'docx';
    $('#op-html').hidden = estado.destino !== 'html';
    $('#op-ppp').hidden = !['png', 'jpg', 'webp'].includes(estado.destino);

    const pendientes = estado.archivos.some((a) => a.destinos.includes(estado.destino) && a.fase !== 'convirtiendo');
    const ocupado = estado.archivos.some((a) => a.fase === 'convirtiendo' || a.fase === 'detectando');
    $('#convertir').disabled = !nucleo.disponible || !estado.destino || !pendientes || ocupado;
    $('#convertir').textContent = ocupado && estado.archivos.some((a) => a.fase === 'convirtiendo') ? 'Convirtiendo…'
      : `Convertir${estado.destino ? ` a ${nombreDe(estado.destino)}` : ''}`;
    $('#guardar-todo').hidden = estado.archivos.filter((a) => a.salida).length < 2;
  }

  $('#destinos').addEventListener('click', (e) => {
    const b = e.target.closest('[data-destino]');
    if (!b) return;
    estado.destino = b.dataset.destino;
    pintarDestinos();
  });

  function segmentado(selector, atributo, alElegir) {
    $(selector).addEventListener('click', (e) => {
      const b = e.target.closest(`[data-${atributo}]`);
      if (!b) return;
      for (const x of $(selector).querySelectorAll('button')) {
        x.classList.toggle('activo', x === b);
        x.setAttribute('aria-checked', String(x === b));
      }
      alElegir(b.dataset[atributo]);
    });
  }
  segmentado('#op-word .segmentado', 'modo', (m) => {
    estado.modoDocx = m;
    $('#ayuda-word').textContent = m === 'exacto'
      ? 'Cada bloque en su sitio exacto: idéntico al original.'
      : 'Párrafos y tablas de verdad, listos para editar.';
  });
  segmentado('#op-html .segmentado', 'html', (m) => { estado.htmlExacto = m === 'exacto'; });

  for (const id of ['#paginas', '#contrasena']) $(id).addEventListener('input', () => { $('#error-opciones').hidden = true; });

  function opciones() {
    return {
      modo_docx: estado.modoDocx,
      paginas: leerPaginas($('#paginas').value),
      html_exacto: estado.htmlExacto,
      ppp: Number($('#ppp').value) || 150,
      contrasena: $('#contrasena').value || null,
    };
  }

  // ---------------------------------------------------------------- Conversión por lotes
  // En el teléfono, de uno en uno: iOS cierra la app si pasa del límite de memoria (cada
  // conversión ya reparte su trabajo entre todos los núcleos).
  const PARALELO = esMovil ? 1 : Math.max(1, Math.min(3, (navigator.hardwareConcurrency || 2) - 1));

  $('#convertir').addEventListener('click', async () => {
    const errorOp = $('#error-opciones');
    let op;
    try {
      op = opciones();
      errorOp.hidden = true;
    } catch (e) {
      errorOp.textContent = mensaje(e);
      errorOp.hidden = false;
      return;
    }
    const destino = estado.destino;
    const cola = [];
    for (const a of estado.archivos) {
      if (a.fase === 'detectando' || a.fase === 'sin-nucleo' || !a.formato || !a.destinos.length) continue;
      if (!a.destinos.includes(destino)) {
        a.fase = 'omitido';
        a.error = `No se puede convertir de ${nombreDe(a.formato)} a ${nombreDe(destino)}.`;
        continue;
      }
      liberarSalida(a);
      a.fase = 'convirtiendo';
      a.intentado = true;
      a.error = null;
      cola.push(a);
    }
    pintar();
    const trabajador = async () => {
      for (let a = cola.shift(); a; a = cola.shift()) {
        const t0 = performance.now();
        try {
          const bytes = await nucleo.convertir(a.nombre, a.bytes, destino, op);
          const d = describirSalida(a.nombre, destino, bytes);
          a.salida = { ...d, bytes, url: URL.createObjectURL(new Blob([bytes], { type: d.mime })), ms: performance.now() - t0 };
          a.fase = 'hecho';
        } catch (e) {
          a.fase = 'error';
          a.error = mensaje(e);
        }
        pintarArchivo(a);
        pintarDestinos();
      }
    };
    await Promise.all(Array.from({ length: PARALELO }, trabajador));
    pintar();
  });

  function liberarSalida(a) {
    if (a.salida?.url) URL.revokeObjectURL(a.salida.url);
    a.salida = null;
  }

  $('#limpiar').addEventListener('click', () => {
    if (estado.archivos.some((a) => a.fase === 'convirtiendo')) return;
    estado.archivos.forEach(liberarSalida);
    estado.archivos = [];
    cerrarVista(true);
    $('#error-opciones').hidden = true;
    pintar();
  });

  $('#guardar-todo').addEventListener('click', async () => {
    for (const a of estado.archivos.filter((x) => x.salida)) {
      // Uno a uno: cada diálogo espera al anterior.
      if (!(await guardarUno(a))) break;
    }
  });

  /** Guarda un resultado; devuelve false si el usuario canceló. */
  async function guardarUno(a) {
    if (!a.salida) return false;
    if (!nucleo.disponible) {
      const enlace = document.createElement('a');
      enlace.href = a.salida.url;
      enlace.download = a.salida.nombre;
      enlace.click();
      return true;
    }
    try {
      const ruta = await nucleo.guardar(a.salida.nombre, a.salida.bytes);
      if (!ruta) return false;
      a.guardadoEn = ruta;
      pintarArchivo(a);
      return true;
    } catch (e) {
      a.error = `No se pudo guardar: ${mensaje(e)}`;
      pintarArchivo(a);
      return false;
    }
  }

  /** `true` si el sistema tiene hoja de compartir archivos (se prueba con uno mínimo). */
  const puedeCompartir = (() => {
    if (!esMovil || typeof navigator.canShare !== 'function') return false;
    try { return navigator.canShare({ files: [new File(['x'], 'x.pdf', { type: 'application/pdf' })] }); } catch { return false; }
  })();
  function compartirUno(a) {
    const { bytes, nombre, mime } = a.salida;
    navigator.share({ files: [new File([bytes], nombre, { type: mime })] }).catch((err) => {
      if (err?.name === 'AbortError') return; // el usuario cerró la hoja
      a.error = `No se pudo compartir: ${mensaje(err)}`;
      pintarArchivo(a);
    });
  }

  // ---------------------------------------------------------------- Lista
  const FASES = {
    detectando: 'Analizando…', listo: 'Listo', convirtiendo: 'Convirtiendo…', hecho: 'Convertido',
    error: 'Error', omitido: 'Omitido', 'sin-nucleo': 'Sin motor',
  };

  function pintar() {
    const lista = $('#lista');
    const vivos = new Set(estado.archivos.map((a) => String(a.id)));
    for (const li of [...lista.children]) if (!vivos.has(li.dataset.id)) li.remove();
    for (const a of estado.archivos) pintarArchivo(a);
    pintarDestinos();
  }

  function pintarArchivo(a) {
    const lista = $('#lista');
    let li = lista.querySelector(`[data-id="${a.id}"]`);
    if (!li) {
      li = document.createElement('li');
      li.dataset.id = a.id;
      lista.append(li);
    }
    li.className = `archivo ${a.fase}`;
    const e = (tag, cls, txt) => { const n = document.createElement(tag); if (cls) n.className = cls; if (txt != null) n.textContent = txt; return n; };

    const tipo = e('div', 'tipo', (a.formato || '?').slice(0, 4));
    const nombre = e('div', 'nombre', a.nombre);
    nombre.title = a.nombre;
    const quitar = e('button', 'quitar', '✕');
    quitar.type = 'button';
    quitar.title = 'Quitar de la lista';
    quitar.setAttribute('aria-label', `Quitar ${a.nombre}`);
    quitar.disabled = a.fase === 'convirtiendo';
    quitar.onclick = () => {
      liberarSalida(a);
      estado.archivos = estado.archivos.filter((x) => x !== a);
      pintar();
    };

    const meta = e('div', 'meta');
    if (a.formato) meta.append(e('span', 'chip formato', nombreDe(a.formato)));
    meta.append(e('span', null, tamano(a.tam)));
    const chipFase = e('span', `chip${a.fase === 'hecho' ? ' hecho' : a.fase === 'error' ? ' fallo' : ''}`, FASES[a.fase] || a.fase);
    meta.append(chipFase);
    if (a.salida) meta.append(e('span', null, `→ ${a.salida.nombre} · ${tamano(a.salida.bytes.length)} · ${(a.salida.ms / 1000).toFixed(1)} s`));

    const progreso = e('div', 'progreso');
    progreso.append(e('i'));
    progreso.setAttribute('role', 'progressbar');
    progreso.setAttribute('aria-label', `Progreso de ${a.nombre}`);
    if (a.fase === 'hecho') progreso.setAttribute('aria-valuenow', '100');

    const partes = [tipo, nombre, quitar, meta];
    if (a.intentado && (a.fase === 'convirtiendo' || a.fase === 'hecho' || a.fase === 'error')) partes.push(progreso);
    if (a.error) partes.push(e('p', `mensaje${a.fase === 'omitido' ? ' omitido' : ''}`, a.error));
    if (a.salida) {
      const acc = e('div', 'archivo-acciones');
      const guardar = e('button', 'principal-accion', nucleo.disponible ? 'Guardar…' : 'Descargar');
      guardar.type = 'button';
      guardar.onclick = () => guardarUno(a);
      acc.append(guardar);
      if (previsualizable(a.salida.ext)) {
        const ver = e('button', null, 'Ver');
        ver.type = 'button';
        ver.onclick = () => abrirVista(a);
        acc.append(ver);
      }
      if (puedeCompartir) {
        const compartir = e('button', null, 'Compartir');
        compartir.type = 'button';
        compartir.onclick = () => compartirUno(a);
        acc.append(compartir);
      }
      if (a.guardadoEn) acc.append(e('span', 'meta', esIOS ? `Guardado: ${a.guardadoEn}` : `Guardado en ${a.guardadoEn}`));
      partes.push(acc);
    }
    li.replaceChildren(...partes);
  }

  // ---------------------------------------------------------------- Vista previa
  const IMAGENES = new Set(['png', 'jpg', 'gif', 'webp', 'bmp', 'svg']);
  const TEXTOS = new Set(['md', 'txt', 'csv', 'json']);
  const previsualizable = (ext) => ext === 'pdf' || ext === 'html' || IMAGENES.has(ext) || TEXTOS.has(ext);

  /** Sin visor de PDF: cada página como imagen, hecha por el núcleo, con «anterior» y «siguiente». */
  async function vistaPaginada(s, cuerpo) {
    const e = (tag, props) => Object.assign(document.createElement(tag), props);
    const caja = e('div', { className: 'imagen' });
    const barra = e('div', { className: 'paginador', hidden: true });
    const antes = e('button', { type: 'button', textContent: '‹', ariaLabel: 'Página anterior' });
    const texto = e('span', {});
    const luego = e('button', { type: 'button', textContent: '›', ariaLabel: 'Página siguiente' });
    barra.append(antes, texto, luego);
    const aviso = e('p', { className: 'vacio', textContent: 'Generando la vista…' });
    caja.append(aviso);
    cuerpo.append(barra, caja);
    let pagina = 1, ultima = Infinity;
    const ir = async (n) => {
      antes.disabled = luego.disabled = true;
      let png;
      try {
        png = await nucleo.convertir(s.nombre, s.bytes, 'png', { paginas: [n], ppp: 150 });
      } catch (err) {
        if (n === 1) { aviso.textContent = `No hay vista previa de PDF en este dispositivo (${mensaje(err)}).`; return; }
        ultima = n - 1; // no hay más páginas: se queda en la que estaba
      }
      if (!caja.isConnected) return; // se cerró o se abrió otra mientras tanto
      if (png) {
        pagina = n;
        const url = URL.createObjectURL(new Blob([png], { type: 'image/png' }));
        liberarVista();
        estado.vistaUrl = url;
        caja.replaceChildren(e('img', { src: url, alt: `Página ${n} de ${s.nombre}` }));
        caja.scrollTop = 0;
      }
      texto.textContent = ultima === Infinity ? `Página ${pagina}` : `Página ${pagina} de ${ultima}`;
      antes.disabled = pagina <= 1;
      luego.disabled = pagina >= ultima;
      barra.hidden = false;
    };
    antes.onclick = () => ir(pagina - 1);
    luego.onclick = () => ir(pagina + 1);
    await ir(1);
  }

  async function abrirVista(a) {
    const s = a.salida;
    const cuerpo = $('#vista-cuerpo');
    $('#vista-titulo').textContent = s.nombre;
    $('#vista').classList.add('abierta');
    cuerpo.replaceChildren();
    if (s.ext === 'html') {
      // srcdoc + sandbox sin scripts: el HTML convertido no puede ejecutar nada.
      const f = document.createElement('iframe');
      f.setAttribute('sandbox', '');
      f.title = `Vista previa de ${s.nombre}`;
      f.srcdoc = new TextDecoder().decode(s.bytes);
      cuerpo.append(f);
    } else if (s.ext === 'pdf') {
      // En iOS un PDF incrustado solo enseña la primera página y no se desplaza.
      if (navigator.pdfViewerEnabled !== false && !esMovil) {
        const o = document.createElement('object');
        o.type = 'application/pdf';
        o.data = s.url;
        o.setAttribute('aria-label', `Vista previa de ${s.nombre}`);
        cuerpo.append(o);
      } else {
        await vistaPaginada(s, cuerpo);
      }
    } else if (IMAGENES.has(s.ext)) {
      const caja = document.createElement('div');
      caja.className = 'imagen';
      caja.append(Object.assign(document.createElement('img'), { src: s.url, alt: s.nombre }));
      cuerpo.append(caja);
    } else {
      const pre = document.createElement('pre');
      const texto = new TextDecoder().decode(s.bytes.subarray(0, 200000));
      pre.textContent = texto + (s.bytes.length > 200000 ? '\n…' : '');
      cuerpo.append(pre);
    }
  }

  function liberarVista() {
    if (estado.vistaUrl) URL.revokeObjectURL(estado.vistaUrl);
    estado.vistaUrl = null;
  }

  function cerrarVista(vaciar) {
    $('#vista').classList.remove('abierta');
    if (vaciar) {
      liberarVista();
      $('#vista-titulo').textContent = 'Vista previa';
      const p = Object.assign(document.createElement('p'), { className: 'vacio' });
      p.innerHTML = 'Convierta un archivo a PDF, HTML o imagen y pulse <strong>Ver</strong> para previsualizarlo aquí.';
      $('#vista-cuerpo').replaceChildren(p);
    }
  }
  $('#vista-cerrar').addEventListener('click', () => cerrarVista(false));
  document.addEventListener('keydown', (e) => { if (e.key === 'Escape') cerrarVista(false); });

  // ---------------------------------------------------------------- Arranque
  $('#aviso-sin-tauri').hidden = nucleo.disponible;
  if (esMovil) $('.zona-titulo').textContent = 'Elija sus archivos';
  pintar();

  /** Recoge los archivos que el sistema mandó abrir («Abrir en…», «Compartir»). */
  async function recogerAbiertos() {
    for (;;) {
      const b = comoBytes(await tauri.core.invoke('abierto'));
      if (b.length < 4) return;
      const n = new DataView(b.buffer, b.byteOffset).getUint32(0, true);
      const nombre = new TextDecoder().decode(b.subarray(4, 4 + n));
      await agregar([new File([b.subarray(4 + n)], nombre)]);
    }
  }
  if (nucleo.disponible) {
    // Primero se escucha y luego se mira la cola: la app pudo arrancar por uno de esos archivos.
    Promise.resolve(tauri.event?.listen('ucx-abierto', () => recogerAbiertos().catch(() => {})))
      .catch(() => {}).then(recogerAbiertos).catch(() => {});
  }

  // Para pruebas automáticas.
  window.ucxUi = { estado, leerPaginas, describirSalida };
})();
