//! **RTF a Word**: palabras de control, grupos, tablas de fuentes y colores, párrafos y
//! caracteres, Unicode (`\u`, `\'hh` con la página de códigos de cada fuente), tablas
//! (`\trowd \cellx \cell \row`, combinadas, bordes, fondos), imágenes PNG/JPEG (`\pict`),
//! hipervínculos y números de página (`\field`), cabecera y pie, y la página.

use crate::modelo::*;

const MAX_PROF: usize = 2000;
const MAX_RTF: usize = 512 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Destino {
    Normal,
    Saltar,
    Fuentes,
    Colores,
    Imagen,
    CampoInstr,
    Titulo,
    /// Número de lista literal (`\listtext`): se conserva como texto.
    TextoLista,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Salida {
    Cuerpo,
    Cabecera,
    Pie,
}

#[derive(Clone, Debug)]
struct Car {
    fuente: i32,
    tam2: i32,
    negrita: bool,
    cursiva: bool,
    subrayado: bool,
    tachado: bool,
    color: i32,
    fondo: i32,
    vertical: i8,
    versalitas: bool,
    mayusculas: bool,
    oculto: bool,
    espaciado: i32,
}

#[derive(Clone, Debug, Default)]
struct Par {
    alineacion: Alineacion,
    izq: i32,
    der: i32,
    primera: i32,
    antes: i32,
    despues: i32,
    linea: i32,
    multiple: bool,
    con_siguiente: bool,
    juntas: bool,
    salto_antes: bool,
    en_tabla: bool,
    fondo: i32,
    bordes: [Option<Borde>; 4],
    tabs: Vec<(f32, TipoTab)>,
    tab_tipo: Option<TipoTab>,
    nivel_titulo: Option<u8>,
    contextual: bool,
    clase: i32,
}

#[derive(Clone, Debug)]
struct Estado {
    destino: Destino,
    salida: Salida,
    car: Car,
    par: Par,
    uc: u32,
    /// Hay `\*` delante (destino opcional: si no se conoce, se salta).
    opcional: bool,
}

#[derive(Clone, Debug, Default)]
struct DefCelda {
    derecha: i32,
    bordes: [Option<Borde>; 4],
    fondo: i32,
    vfusion: Option<bool>,
    hfusion: Option<bool>,
    vertical: Vertical,
    /// Márgenes internos en twips: arriba, izquierda, abajo, derecha.
    margenes: [Option<i32>; 4],
}

#[derive(Clone, Debug, Default)]
struct DefFila {
    margenes: [Option<i32>; 4],
    izquierda: i32,
    celdas: Vec<DefCelda>,
    alto: i32,
    alineacion: Option<Alineacion>,
    cabecera: bool,
    hueco: i32,
}

/// A qué se aplican `\brdrs \brdrwN \brdrcfN`.
#[derive(Clone, Copy, Debug)]
enum DestBorde {
    Nada,
    Par(usize),
    Celda(usize),
}

struct Fuente {
    nombre: String,
    pagina: u16,
}

struct Imagen0 {
    hex: Vec<u8>,
    bin: Vec<u8>,
    tipo: &'static str,
    w: i32,
    h: i32,
    wgoal: i32,
    hgoal: i32,
    escx: i32,
    escy: i32,
}

struct Campo {
    instr: String,
    /// (salida, índice en el párrafo donde empieza el resultado, profundidad del grupo)
    inicio: (usize, usize),
    prof: usize,
}

struct Lector {
    pila: Vec<Estado>,
    fuentes: Vec<(i32, Fuente)>,
    fuente_def: i32,
    colores: Vec<Option<Rgb>>,
    color_actual: (Option<u8>, Option<u8>, Option<u8>),
    pagina_ansi: u16,
    pendiente: Vec<u8>,
    pendiente_car: Option<(EstiloCar, u16)>,
    saltar_uc: u32,
    // Salidas.
    cuerpo: Vec<Bloque>,
    cabecera: Vec<Bloque>,
    pie: Vec<Bloque>,
    linea: Vec<Linea>,
    // Tabla en curso.
    def_fila: DefFila,
    def_celda: DefCelda,
    celdas: Vec<Vec<Bloque>>,
    celda: Vec<Bloque>,
    filas: Vec<(DefFila, Vec<Vec<Bloque>>)>,
    dest_borde: DestBorde,
    imagen: Option<Imagen0>,
    campos: Vec<Campo>,
    titulo: String,
    pagina: Pagina,
    estilos_titulo: Vec<(i32, u8)>,
    texto_lista: bool,
    alto_sustituto: Option<u32>,
}

fn pagina_de_charset(cs: i32) -> Option<u16> {
    Some(match cs {
        0 | 1 => return None,
        2 => 42,
        77 => 10000,
        128 => 932,
        129 => 949,
        130 => 1361,
        134 => 936,
        136 => 950,
        161 => 1253,
        162 => 1254,
        163 => 1258,
        177 => 1255,
        178 => 1256,
        186 => 1257,
        204 => 1251,
        222 => 874,
        238 => 1250,
        _ => return None,
    })
}

fn codificacion(cp: u16) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match cp {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        10000 => MACINTOSH,
        65001 => UTF_8,
        _ => WINDOWS_1252,
    }
}

/// Un byte de una fuente de símbolos a Unicode (lo más visto: viñetas).
fn simbolo(b: u8) -> char {
    match b {
        0xB7 => '•',
        0xA7 => '▪',
        0xD8 => '➢',
        0xFC => '✓',
        0x6F => '○',
        0x71 => '❑',
        0x76 => '❖',
        0xA8 => '■',
        b if b < 0x80 => b as char,
        b => char::from_u32(0xF000 + b as u32).unwrap_or('•'),
    }
}

impl Lector {
    fn nuevo() -> Lector {
        Lector {
            pila: vec![Estado {
                destino: Destino::Normal,
                salida: Salida::Cuerpo,
                car: Car {
                    fuente: -1,
                    tam2: 24,
                    negrita: false,
                    cursiva: false,
                    subrayado: false,
                    tachado: false,
                    color: 0,
                    fondo: 0,
                    vertical: 0,
                    versalitas: false,
                    mayusculas: false,
                    oculto: false,
                    espaciado: 0,
                },
                par: Par {
                    multiple: true,
                    ..Default::default()
                },
                uc: 1,
                opcional: false,
            }],
            fuentes: Vec::new(),
            fuente_def: 0,
            colores: Vec::new(),
            color_actual: (None, None, None),
            pagina_ansi: 1252,
            pendiente: Vec::new(),
            pendiente_car: None,
            saltar_uc: 0,
            cuerpo: Vec::new(),
            cabecera: Vec::new(),
            pie: Vec::new(),
            linea: Vec::new(),
            def_fila: DefFila::default(),
            def_celda: DefCelda::default(),
            celdas: Vec::new(),
            celda: Vec::new(),
            filas: Vec::new(),
            dest_borde: DestBorde::Nada,
            imagen: None,
            campos: Vec::new(),
            titulo: String::new(),
            pagina: Pagina {
                ancho: 612.0,
                alto: 792.0,
                margenes: [72.0, 90.0, 72.0, 90.0],
                ..Default::default()
            },
            estilos_titulo: Vec::new(),
            texto_lista: false,
            alto_sustituto: None,
        }
    }

    fn st(&mut self) -> &mut Estado {
        self.pila.last_mut().expect("pila")
    }
    fn est(&self) -> &Estado {
        self.pila.last().expect("pila")
    }

    fn fuente(&self, i: i32) -> Option<&Fuente> {
        let i = if i < 0 { self.fuente_def } else { i };
        self.fuentes.iter().find(|(k, _)| *k == i).map(|(_, f)| f)
    }

    fn color(&self, i: i32) -> Option<Rgb> {
        if i <= 0 {
            None
        } else {
            self.colores.get(i as usize).copied().flatten()
        }
    }

    fn car_actual(&self) -> (EstiloCar, u16) {
        let c = &self.est().car;
        let f = self.fuente(c.fuente);
        let pagina = f.map(|f| f.pagina).unwrap_or(self.pagina_ansi);
        let nombre = f.map(|f| f.nombre.clone()).filter(|n| !n.is_empty());
        let e = EstiloCar {
            fuente: if pagina == 42 { None } else { nombre },
            tam: Some((c.tam2 as f32 / 2.0).clamp(1.0, 1600.0)),
            negrita: Some(c.negrita),
            cursiva: Some(c.cursiva),
            subrayado: Some(c.subrayado),
            tachado: Some(c.tachado),
            color: self.color(c.color),
            fondo: self.color(c.fondo),
            vertical: c.vertical,
            versalitas: c.versalitas,
            mayusculas: c.mayusculas,
            oculto: c.oculto,
            espaciado: if c.espaciado != 0 {
                Some(c.espaciado as f32 / 20.0)
            } else {
                None
            },
        };
        (e, pagina)
    }

    /// Pasa los bytes pendientes a texto.
    fn volcar(&mut self) {
        if self.pendiente.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.pendiente);
        let (e, pagina) = self
            .pendiente_car
            .take()
            .unwrap_or_else(|| self.car_actual());
        let s: String = if pagina == 42 {
            bytes.iter().map(|b| simbolo(*b)).collect()
        } else {
            codificacion(pagina)
                .decode_without_bom_handling(&bytes)
                .0
                .into_owned()
        };
        self.texto(&s, e);
    }

    fn texto(&mut self, s: &str, e: EstiloCar) {
        let d = self.est().destino;
        match d {
            Destino::Normal | Destino::TextoLista => {}
            Destino::Fuentes => {
                if let Some((_, f)) = self.fuentes.last_mut() {
                    f.nombre.push_str(s);
                }
                return;
            }
            Destino::CampoInstr => {
                if let Some(c) = self.campos.last_mut()
                    && c.instr.len() < 4096
                {
                    c.instr.push_str(s);
                }
                return;
            }
            Destino::Titulo => {
                if self.titulo.len() < 1000 {
                    self.titulo.push_str(s);
                }
                return;
            }
            _ => return,
        }
        if s.is_empty() {
            return;
        }
        if let Some(Linea::Texto(t, e0)) = self.linea.last_mut()
            && *e0 == e
        {
            if t.len() < (1 << 24) {
                t.push_str(s);
            }
            return;
        }
        self.linea.push(Linea::Texto(s.to_string(), e));
    }

    fn byte(&mut self, b: u8) {
        if self.saltar_uc > 0 {
            self.saltar_uc -= 1;
            return;
        }
        match self.est().destino {
            Destino::Imagen => {
                if let Some(im) = self.imagen.as_mut()
                    && b.is_ascii_hexdigit()
                    && im.hex.len() < (128 << 20)
                {
                    im.hex.push(b);
                }
                return;
            }
            Destino::Saltar | Destino::Colores => return,
            _ => {}
        }
        let car = self.car_actual();
        if self
            .pendiente_car
            .as_ref()
            .is_some_and(|c| c.0 != car.0 || c.1 != car.1)
        {
            self.volcar();
        }
        if self.pendiente_car.is_none() {
            self.pendiente_car = Some(car);
        }
        self.pendiente.push(b);
    }

    fn unicode(&mut self, c: char) {
        self.volcar();
        let (e, _) = self.car_actual();
        let mut b = [0u8; 4];
        let s = c.encode_utf8(&mut b);
        self.texto(s, e);
        self.saltar_uc = self.est().uc;
    }

    fn estilo_par(&self) -> EstiloPar {
        let p = &self.est().par;
        let tw = |v: i32| v as f32 / 20.0;
        EstiloPar {
            alineacion: Some(p.alineacion),
            sangria_izq: Some(tw(p.izq)),
            sangria_der: Some(tw(p.der)),
            primera: Some(tw(p.primera)),
            antes: Some(tw(p.antes)),
            despues: Some(tw(p.despues)),
            interlineado: if p.linea == 0 {
                Some(Interlineado::Multiple(1.0))
            } else if p.multiple {
                Some(Interlineado::Multiple(
                    (p.linea.unsigned_abs() as f32 / 240.0).clamp(0.25, 10.0),
                ))
            } else if p.linea < 0 {
                Some(Interlineado::Exacto(tw(-p.linea)))
            } else {
                Some(Interlineado::Minimo(tw(p.linea)))
            },
            fondo: self.color(p.fondo),
            bordes: p.bordes,
            salto_antes: p.salto_antes,
            con_siguiente: p.con_siguiente,
            juntas: p.juntas,
            tabs: p.tabs.clone(),
            contextual: p.contextual,
        }
    }

    /// Cierra el párrafo (por `\par`, `\cell` o el final).
    fn parrafo(&mut self, fin_celda: bool) {
        self.volcar();
        let (car, _) = self.car_actual();
        let estilo = self.estilo_par();
        let titulo = self.est().par.nivel_titulo;
        let contenido = std::mem::take(&mut self.linea);
        let clase = Some(format!("{}", self.est().par.clase));
        let p = Parrafo {
            estilo,
            car,
            contenido,
            titulo,
            lista: None,
            clase,
        };
        let en_tabla = self.est().par.en_tabla || fin_celda;
        match self.est().salida {
            Salida::Cabecera => self.cabecera.push(Bloque::Parrafo(p)),
            Salida::Pie => self.pie.push(Bloque::Parrafo(p)),
            Salida::Cuerpo if en_tabla => self.celda.push(Bloque::Parrafo(p)),
            Salida::Cuerpo => {
                self.cerrar_tabla();
                self.cuerpo.push(Bloque::Parrafo(p));
            }
        }
    }

    fn celda(&mut self) {
        if !self.linea.is_empty() || !self.pendiente.is_empty() || self.celda.is_empty() {
            self.parrafo(true);
        }
        let c = std::mem::take(&mut self.celda);
        if self.celdas.len() < 1000 {
            self.celdas.push(c);
        }
    }

    fn fila(&mut self) {
        if !self.linea.is_empty() || !self.pendiente.is_empty() || !self.celda.is_empty() {
            self.celda();
        }
        let celdas = std::mem::take(&mut self.celdas);
        if self.filas.len() < 50_000 {
            self.filas.push((self.def_fila.clone(), celdas));
        }
    }

    fn cerrar_tabla(&mut self) {
        if !self.celda.is_empty() || !self.celdas.is_empty() {
            self.fila();
        }
        if self.filas.is_empty() {
            return;
        }
        let filas = std::mem::take(&mut self.filas);
        // La rejilla: todos los límites de celda de todas las filas.
        let mut limites: Vec<i32> = Vec::new();
        for (d, cs) in &filas {
            limites.push(d.izquierda);
            let mut previo = d.izquierda;
            for (i, _) in cs.iter().enumerate() {
                let x = d
                    .celdas
                    .get(i)
                    .map(|c| c.derecha)
                    .unwrap_or(previo + 1440)
                    .max(previo + 1);
                limites.push(x);
                previo = x;
            }
        }
        limites.sort_unstable();
        limites.dedup_by(|a, b| (*a - *b).abs() < 20);
        if limites.len() > 1025 {
            limites.truncate(1025);
        }
        let col_de = |x: i32| {
            limites
                .iter()
                .enumerate()
                .min_by_key(|(_, l)| (*l - x).abs())
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        let mut t = Tabla {
            anchos: limites
                .windows(2)
                .map(|w| (w[1] - w[0]) as f32 / 20.0)
                .collect(),
            ..Default::default()
        };
        if let Some((d, _)) = filas.first() {
            t.sangria = (d.izquierda + d.hueco) as f32 / 20.0;
            t.sangria = t.sangria.clamp(-200.0, 600.0);
            t.alineacion = d.alineacion;
        }
        for (d, cs) in filas {
            let mut fila = Fila {
                alto: if d.alto != 0 {
                    Some(((d.alto.unsigned_abs() as f32) / 20.0, d.alto < 0))
                } else {
                    None
                },
                cabecera: d.cabecera,
                celdas: Vec::new(),
            };
            let mut previo = d.izquierda;
            let mut col_prev = col_de(d.izquierda);
            for (i, bloques) in cs.into_iter().enumerate() {
                let def = d.celdas.get(i).cloned().unwrap_or_else(|| DefCelda {
                    derecha: previo + 1440,
                    ..Default::default()
                });
                let x = def.derecha.max(previo + 1);
                previo = x;
                let col = col_de(x);
                let span = col.saturating_sub(col_prev).max(1) as u32;
                col_prev = col;
                // Combinación horizontal a la antigua (\clmrg): se une a la anterior.
                if def.hfusion == Some(false)
                    && let Some(ant) = fila.celdas.last_mut()
                {
                    ant.columnas += span;
                    continue;
                }
                fila.celdas.push(Celda {
                    columnas: span,
                    combinar_v: def.vfusion,
                    bloques: if def.vfusion == Some(false) {
                        Vec::new()
                    } else {
                        bloques
                    },
                    fondo: self.color(def.fondo),
                    bordes: def.bordes,
                    vertical: def.vertical,
                    margenes: Some(std::array::from_fn(|k| {
                        def.margenes[k]
                            .or(d.margenes[k])
                            .unwrap_or(if k % 2 == 1 { d.hueco } else { 0 })
                            .clamp(0, 4000) as f32
                            / 20.0
                    })),
                });
            }
            t.filas.push(fila);
        }
        self.cuerpo.push(Bloque::Tabla(t));
    }

    fn fin_imagen(&mut self) {
        let Some(im) = self.imagen.take() else { return };
        if im.tipo.is_empty() {
            return;
        }
        let datos = if !im.bin.is_empty() {
            im.bin
        } else {
            im.hex
                .chunks_exact(2)
                .map(|p| (hexv(p[0]) << 4) | hexv(p[1]))
                .collect()
        };
        if datos.is_empty() {
            return;
        }
        // El tamaño: el objetivo (twips) por la escala; si no, el de la imagen.
        let (px_w, px_h) = tam_imagen(&datos)
            .map(|(a, b)| (a as f32 * 0.75, b as f32 * 0.75))
            .unwrap_or((im.w as f32 * 0.75, im.h as f32 * 0.75));
        let mut w = if im.wgoal > 0 {
            im.wgoal as f32 / 20.0
        } else if im.tipo == "emf" || im.tipo == "wmf" {
            im.w as f32 / 100.0 * 72.0 / 25.4 * 0.0 + px_w
        } else {
            px_w
        };
        let mut h = if im.hgoal > 0 {
            im.hgoal as f32 / 20.0
        } else {
            px_h
        };
        if im.escx > 0 {
            w *= im.escx as f32 / 100.0;
        }
        if im.escy > 0 {
            h *= im.escy as f32 / 100.0;
        }
        if self.est().destino != Destino::Normal
            && self.pila.len() >= 2
            && self.pila[self.pila.len() - 2].destino != Destino::Normal
        {
            return;
        }
        self.volcar();
        self.linea.push(Linea::Imagen(Imagen {
            datos,
            ancho: w.clamp(1.0, 2000.0),
            alto: h.clamp(1.0, 2000.0),
        }));
    }

    fn fin_campo(&mut self) {
        let Some(c) = self.campos.pop() else { return };
        self.volcar();
        let instr = c.instr.trim().to_string();
        let mayus = instr.to_ascii_uppercase();
        let inicio = c.inicio;
        if mayus.starts_with("HYPERLINK") {
            let resto = instr[9..].trim();
            let ancla = resto.contains("\\l");
            let url = resto
                .split('"')
                .nth(1)
                .map(String::from)
                .unwrap_or_else(|| resto.split_whitespace().next().unwrap_or("").to_string());
            if url.is_empty() {
                return;
            }
            let url = if ancla && !url.contains("://") {
                format!("#{url}")
            } else {
                url
            };
            let dentro = separar(&mut self.linea, inicio);
            if !dentro.is_empty() {
                self.linea.push(Linea::Enlace(url, dentro));
            }
        } else if mayus.starts_with("PAGE") && !mayus.starts_with("PAGEREF")
            || mayus.starts_with("NUMPAGES")
        {
            let cola = separar(&mut self.linea, inicio);
            let e = cola
                .iter()
                .find_map(|l| {
                    if let Linea::Texto(_, e) = l {
                        Some(e.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| self.car_actual().0);
            self.linea.push(if mayus.starts_with("PAGE") {
                Linea::NumPagina(e)
            } else {
                Linea::NumPaginas(e)
            });
        }
    }

    fn palabra(&mut self, w: &str, n: Option<i32>) {
        let v = n.unwrap_or(1);
        let on = n.map(|x| x != 0).unwrap_or(true);
        // Destinos.
        match w {
            "fonttbl" => return self.st().destino = Destino::Fuentes,
            "colortbl" => return self.st().destino = Destino::Colores,
            "stylesheet" | "listtable" | "listoverridetable" | "revtbl" | "rsidtbl"
            | "generator" | "xmlnstbl" | "themedata" | "colorschememapping" | "latentstyles"
            | "datastore" | "pgdsctbl" | "fldtype" | "bkmkstart" | "bkmkend" | "footnote"
            | "annotation" | "atnid" | "atnauthor" | "comment" | "nonshppict" | "private"
            | "pnseclvl" | "pn" | "pntxta" | "pntxtb" | "objdata" | "objclass"
            | "datafield" | "formfield" | "author" | "operator" | "subject" | "keywords"
            | "doccomm" | "company" | "category" | "creatim" | "revtim" | "printim" | "buptim"
            | "userprops" | "mmathPr" | "wgrffmtfilter" | "xe" | "tc" | "txe" | "ftnsep"
            | "ftnsepc" | "aftnsep" | "aftnsepc" | "docvar" | "passwordhash" | "ud" | "sp"
            | "picprop" | "blipuid" | "shpinst" | "shptxt" | "hlinkbase" | "listpicture" => {
                return self.st().destino = Destino::Saltar;
            }
            "info" => return,
            "title" => return self.st().destino = Destino::Titulo,
            "listtext" | "pntext" => {
                // El número literal de la lista: texto normal.
                self.volcar();
                self.st().destino = Destino::TextoLista;
                self.texto_lista = true;
                return;
            }
            "pict" => {
                self.volcar();
                self.imagen = Some(Imagen0 {
                    hex: Vec::new(),
                    bin: Vec::new(),
                    tipo: "",
                    w: 0,
                    h: 0,
                    wgoal: 0,
                    hgoal: 0,
                    escx: 100,
                    escy: 100,
                });
                self.st().destino = Destino::Imagen;
                return;
            }
            "field" => {
                self.volcar();
                let prof = self.pila.len();
                let inicio = marca(&self.linea);
                if self.campos.len() < 64 {
                    self.campos.push(Campo {
                        instr: String::new(),
                        inicio,
                        prof,
                    });
                }
                return;
            }
            "fldinst" => return self.st().destino = Destino::CampoInstr,
            "fldrslt" => {
                self.volcar();
                if let Some(c) = self.campos.last_mut() {
                    c.inicio = marca(&self.linea);
                }
                return;
            }
            "header" | "headerr" | "headerf" => {
                self.volcar();
                if self.cabecera.is_empty() || w == "header" || w == "headerr" {
                    self.cabecera.clear();
                    self.st().salida = Salida::Cabecera;
                } else {
                    self.st().destino = Destino::Saltar;
                }
                return;
            }
            "footer" | "footerr" | "footerf" => {
                self.volcar();
                if self.pie.is_empty() || w == "footer" || w == "footerr" {
                    self.pie.clear();
                    self.st().salida = Salida::Pie;
                } else {
                    self.st().destino = Destino::Saltar;
                }
                return;
            }
            "headerl" | "footerl" => return self.st().destino = Destino::Saltar,
            "shppict" | "shprslt" | "result" | "object" | "shp" | "shpgrp" => return,
            _ => {}
        }
        let d = self.est().destino;
        if d == Destino::Imagen {
            if let Some(im) = self.imagen.as_mut() {
                match w {
                    "pngblip" => im.tipo = "png",
                    "jpegblip" => im.tipo = "jpeg",
                    "emfblip" => im.tipo = "emf",
                    "wmetafile" => im.tipo = "wmf",
                    "dibitmap" | "wbitmap" => im.tipo = "",
                    "picw" => im.w = v,
                    "pich" => im.h = v,
                    "picwgoal" => im.wgoal = v,
                    "pichgoal" => im.hgoal = v,
                    "picscalex" => im.escx = v,
                    "picscaley" => im.escy = v,
                    _ => {}
                }
            }
            return;
        }
        if d == Destino::Fuentes {
            match w {
                "f" => {
                    self.volcar_fuente();
                    if self.fuentes.len() < 10_000 {
                        self.fuentes.push((
                            v,
                            Fuente {
                                nombre: String::new(),
                                pagina: self.pagina_ansi,
                            },
                        ));
                    }
                }
                "fcharset" => {
                    if let Some((_, f)) = self.fuentes.last_mut()
                        && let Some(p) = pagina_de_charset(v)
                    {
                        f.pagina = p;
                    }
                }
                "cpg" => {
                    if let Some((_, f)) = self.fuentes.last_mut() {
                        f.pagina = v.clamp(0, 65535) as u16;
                    }
                }
                _ => {}
            }
            return;
        }
        if d == Destino::Colores {
            let c = v.clamp(0, 255) as u8;
            match w {
                "red" => self.color_actual.0 = Some(c),
                "green" => self.color_actual.1 = Some(c),
                "blue" => self.color_actual.2 = Some(c),
                _ => {}
            }
            return;
        }
        if d == Destino::Saltar {
            return;
        }
        // Texto especial.
        let especial = match w {
            "tab" => {
                self.volcar();
                let (e, _) = self.car_actual();
                if matches!(self.est().destino, Destino::Normal | Destino::TextoLista) {
                    self.linea.push(Linea::Tab(e));
                }
                return;
            }
            "line" => {
                self.volcar();
                self.linea.push(Linea::Salto);
                return;
            }
            "page" => {
                self.volcar();
                if self.est().salida == Salida::Cuerpo && !self.est().par.en_tabla {
                    self.linea.push(Linea::SaltoPagina);
                }
                return;
            }
            "emdash" => Some('—'),
            "endash" => Some('–'),
            "bullet" => Some('•'),
            "lquote" => Some('‘'),
            "rquote" => Some('’'),
            "ldblquote" => Some('“'),
            "rdblquote" => Some('”'),
            "emspace" => Some('\u{2003}'),
            "enspace" => Some('\u{2002}'),
            "qmspace" => Some('\u{2005}'),
            "zwj" => Some('\u{200d}'),
            "zwnj" => Some('\u{200c}'),
            _ => None,
        };
        if let Some(c) = especial {
            self.volcar();
            let (e, _) = self.car_actual();
            self.texto(&c.to_string(), e);
            return;
        }
        match w {
            "u" => {
                let cp = if v < 0 { (v + 65536) as u32 } else { v as u32 };
                // Sustitutos UTF-16 en dos \u seguidos.
                if (0xD800..0xDC00).contains(&cp) {
                    self.volcar();
                    self.alto_sustituto = Some(cp);
                    self.saltar_uc = self.est().uc;
                    return;
                }
                if (0xDC00..0xE000).contains(&cp) {
                    if let Some(a) = self.alto_sustituto.take() {
                        let c = 0x10000 + ((a - 0xD800) << 10) + (cp - 0xDC00);
                        self.unicode(char::from_u32(c).unwrap_or('\u{fffd}'));
                    }
                    return;
                }
                let c = char::from_u32(cp).unwrap_or('\u{fffd}');
                // Las fuentes de símbolos en Unicode: U+F0xx.
                let c = if (0xF020..0xF100).contains(&cp) {
                    simbolo((cp - 0xF000) as u8)
                } else {
                    c
                };
                self.unicode(c);
            }
            "uc" => self.st().uc = v.clamp(0, 10) as u32,
            "ansicpg" => self.pagina_ansi = v.clamp(0, 65535) as u16,
            "mac" => self.pagina_ansi = 10000,
            "pc" => self.pagina_ansi = 437,
            "deff" => self.fuente_def = v,
            "par" => {
                if self.texto_lista {
                    return;
                }
                self.parrafo(false);
            }
            "sect" => {
                self.volcar();
            }
            "cell" => {
                self.celda();
            }
            "nestcell" => {
                self.volcar();
                let (e, _) = self.car_actual();
                self.linea.push(Linea::Tab(e));
            }
            "nestrow" => self.linea.push(Linea::Salto),
            "row" => self.fila(),
            "pard" => {
                self.volcar();
                let p = &mut self.st().par;
                *p = Par {
                    multiple: true,
                    ..Default::default()
                };
            }
            "plain" => {
                self.volcar();
                let c = &mut self.st().car;
                *c = Car {
                    fuente: -1,
                    tam2: 24,
                    negrita: false,
                    cursiva: false,
                    subrayado: false,
                    tachado: false,
                    color: 0,
                    fondo: 0,
                    vertical: 0,
                    versalitas: false,
                    mayusculas: false,
                    oculto: false,
                    espaciado: 0,
                };
            }
            "contextualspace" => self.st().par.contextual = on,
            "trpaddt" => self.def_fila.margenes[0] = Some(v),
            "trpaddl" => self.def_fila.margenes[1] = Some(v),
            "trpaddb" => self.def_fila.margenes[2] = Some(v),
            "trpaddr" => self.def_fila.margenes[3] = Some(v),
            // \clpadt es el izquierdo y \clpadl el de arriba (así lo escribe Word).
            "clpadl" => self.def_celda.margenes[0] = Some(v),
            "clpadt" => self.def_celda.margenes[1] = Some(v),
            "clpadb" => self.def_celda.margenes[2] = Some(v),
            "clpadr" => self.def_celda.margenes[3] = Some(v),
            "s" => {
                self.st().par.clase = v;
                if let Some((_, n)) = self.estilos_titulo.iter().find(|(s, _)| *s == v) {
                    let n = *n;
                    self.st().par.nivel_titulo = Some(n);
                } else {
                    self.st().par.nivel_titulo = None;
                }
            }
            "outlinelevel" => {
                self.st().par.nivel_titulo = if (0..6).contains(&v) {
                    Some(v as u8 + 1)
                } else {
                    None
                }
            }
            // Párrafo.
            "ql" => self.st().par.alineacion = Alineacion::Izquierda,
            "qc" => self.st().par.alineacion = Alineacion::Centro,
            "qr" => self.st().par.alineacion = Alineacion::Derecha,
            "qj" | "qd" => self.st().par.alineacion = Alineacion::Justificada,
            "li" | "lin" => self.st().par.izq = v.clamp(-31680, 31680),
            "ri" | "rin" => self.st().par.der = v.clamp(-31680, 31680),
            "fi" => self.st().par.primera = v.clamp(-31680, 31680),
            "sb" => self.st().par.antes = v.clamp(0, 31680),
            "sa" => self.st().par.despues = v.clamp(0, 31680),
            "sl" => self.st().par.linea = v.clamp(-31680, 31680),
            "slmult" => self.st().par.multiple = on,
            "keepn" => self.st().par.con_siguiente = on,
            "keep" => self.st().par.juntas = on,
            "pagebb" => self.st().par.salto_antes = on,
            "intbl" => self.st().par.en_tabla = true,
            "cbpat" => self.st().par.fondo = v,
            "tqr" => self.st().par.tab_tipo = Some(TipoTab::Derecha),
            "tqc" => self.st().par.tab_tipo = Some(TipoTab::Centro),
            "tqdec" => self.st().par.tab_tipo = Some(TipoTab::Decimal),
            "tx" | "tb" => {
                let p = &mut self.st().par;
                let t = p.tab_tipo.take().unwrap_or(TipoTab::Izquierda);
                if p.tabs.len() < 64 {
                    p.tabs.push((v as f32 / 20.0, t));
                }
            }
            "brdrt" => self.dest_borde = DestBorde::Par(0),
            "brdrl" => self.dest_borde = DestBorde::Par(1),
            "brdrb" => self.dest_borde = DestBorde::Par(2),
            "brdrr" => self.dest_borde = DestBorde::Par(3),
            "box" => self.dest_borde = DestBorde::Par(4),
            "clbrdrt" => self.dest_borde = DestBorde::Celda(0),
            "clbrdrl" => self.dest_borde = DestBorde::Celda(1),
            "clbrdrb" => self.dest_borde = DestBorde::Celda(2),
            "clbrdrr" => self.dest_borde = DestBorde::Celda(3),
            "brdrs" | "brdrth" | "brdrsh" | "brdrdb" | "brdrdot" | "brdrdash" | "brdrhair"
            | "brdrthtnsg" | "brdrtnthsg" | "brdrdashsm" | "brdrdashd" | "brdrdashdd"
            | "brdrtriple" | "brdrwavy" | "brdrinset" | "brdroutset" => {
                let tipo = match w {
                    "brdrdb" => TipoLinea::Doble,
                    "brdrdot" => TipoLinea::Punteada,
                    "brdrdash" | "brdrdashsm" | "brdrdashd" | "brdrdashdd" => {
                        TipoLinea::Discontinua
                    }
                    _ => TipoLinea::Simple,
                };
                let grueso = if w == "brdrth" { 1.5 } else { 0.5 };
                self.borde(|b| {
                    b.tipo = tipo;
                    b.grosor = grueso;
                });
            }
            "brdrnone" | "brdrnil" => self.borde(|b| b.grosor = 0.0),
            "brdrw" => self.borde(|b| {
                if b.grosor > 0.0 {
                    b.grosor = (v as f32 / 20.0).clamp(0.25, 6.0)
                }
            }),
            "brdrcf" => {
                let c = self.color(v).unwrap_or([0, 0, 0]);
                self.borde(|b| b.color = c);
            }
            // Carácter.
            "b" => self.st().car.negrita = on,
            "i" => self.st().car.cursiva = on,
            "ul" | "uld" | "uldb" | "ulth" | "ulw" | "uldash" | "ulwave" => {
                self.st().car.subrayado = on
            }
            "ulnone" => self.st().car.subrayado = false,
            "strike" | "striked" => self.st().car.tachado = on,
            "f" => {
                self.st().car.fuente = v;
            }
            "fs" => self.st().car.tam2 = v.clamp(2, 3200),
            "cf" => self.st().car.color = v,
            "cb" | "highlight" | "chcbpat" => self.st().car.fondo = v,
            "super" => self.st().car.vertical = 1,
            "sub" => self.st().car.vertical = -1,
            "nosupersub" => self.st().car.vertical = 0,
            "up" if v > 0 => self.st().car.vertical = 1,
            "dn" if v > 0 => self.st().car.vertical = -1,
            "scaps" => self.st().car.versalitas = on,
            "caps" => self.st().car.mayusculas = on,
            "v" => self.st().car.oculto = on,
            "expndtw" => self.st().car.espaciado = v.clamp(-2000, 2000),
            // Fila de tabla.
            "trowd" => {
                self.def_fila = DefFila::default();
                self.def_celda = DefCelda::default();
            }
            "trleft" => self.def_fila.izquierda = v,
            "trgaph" => self.def_fila.hueco = v.clamp(0, 2000),
            "trrh" => self.def_fila.alto = v.clamp(-31680, 31680),
            "trqc" => self.def_fila.alineacion = Some(Alineacion::Centro),
            "trqr" => self.def_fila.alineacion = Some(Alineacion::Derecha),
            "trhdr" => self.def_fila.cabecera = true,
            "clcbpat" => self.def_celda.fondo = v,
            "clvmgf" => self.def_celda.vfusion = Some(true),
            "clvmrg" => self.def_celda.vfusion = Some(false),
            "clmgf" => self.def_celda.hfusion = Some(true),
            "clmrg" => self.def_celda.hfusion = Some(false),
            "clvertalc" => self.def_celda.vertical = Vertical::Centro,
            "clvertalb" => self.def_celda.vertical = Vertical::Abajo,
            "cellx" => {
                let mut c = std::mem::take(&mut self.def_celda);
                c.derecha = v;
                if self.def_fila.celdas.len() < 1000 {
                    self.def_fila.celdas.push(c);
                }
                self.dest_borde = DestBorde::Nada;
            }
            // Página.
            "paperw" | "pgwsxn" => self.pagina.ancho = (v as f32 / 20.0).clamp(72.0, 1584.0),
            "paperh" | "pghsxn" => self.pagina.alto = (v as f32 / 20.0).clamp(72.0, 1584.0),
            "margl" | "marglsxn" => self.pagina.margenes[3] = (v as f32 / 20.0).clamp(0.0, 500.0),
            "margr" | "margrsxn" => self.pagina.margenes[1] = (v as f32 / 20.0).clamp(0.0, 500.0),
            "margt" | "margtsxn" => self.pagina.margenes[0] = (v as f32 / 20.0).clamp(0.0, 500.0),
            "margb" | "margbsxn" => self.pagina.margenes[2] = (v as f32 / 20.0).clamp(0.0, 500.0),
            "headery" => self.pagina.dist_cabecera = (v as f32 / 20.0).clamp(0.0, 500.0),
            "footery" => self.pagina.dist_pie = (v as f32 / 20.0).clamp(0.0, 500.0),
            "cols" => self.pagina.columnas = v.clamp(1, 10) as u32,
            _ => {}
        }
    }

    fn borde(&mut self, f: impl Fn(&mut Borde)) {
        match self.dest_borde {
            DestBorde::Par(i) => {
                let p = &mut self.st().par;
                let rango = if i == 4 { 0..4 } else { i..i + 1 };
                for k in rango {
                    let b = p.bordes[k].get_or_insert(Borde::fino());
                    f(b);
                }
            }
            DestBorde::Celda(i) => {
                let b = self.def_celda.bordes[i].get_or_insert(Borde::fino());
                f(b);
            }
            DestBorde::Nada => {}
        }
    }

    fn volcar_fuente(&mut self) {
        if let Some((_, f)) = self.fuentes.last_mut() {
            let n = f.nombre.trim().trim_end_matches(';').trim().to_string();
            f.nombre = n;
        }
    }

    fn abrir(&mut self) {
        self.volcar();
        let mut e = self.est().clone();
        e.opcional = false;
        if self.pila.len() < MAX_PROF {
            self.pila.push(e);
        } else {
            // Demasiado hondo: lo de dentro se salta.
            e.destino = Destino::Saltar;
            self.pila.push(e);
            self.pila.truncate(MAX_PROF + 1);
        }
    }

    fn cerrar(&mut self) {
        self.volcar();
        let d = self.est().destino;
        match d {
            Destino::Imagen => self.fin_imagen(),
            Destino::Fuentes => self.volcar_fuente(),
            Destino::Colores => {}
            Destino::TextoLista => {
                self.texto_lista = false;
            }
            _ => {}
        }
        if self.pila.len() <= 1 {
            return;
        }
        let prof = self.pila.len();
        if self.campos.last().is_some_and(|c| c.prof == prof) {
            self.fin_campo();
        }
        let salida_antes = self.est().salida;
        self.pila.pop();
        // Fin de la cabecera o el pie: el párrafo pendiente se queda allí.
        if salida_antes != self.est().salida && !self.linea.is_empty() {
            let s = self.est().salida;
            self.st().salida = salida_antes;
            self.parrafo(false);
            self.st().salida = s;
        }
    }
}

fn hexv(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        b'A'..=b'F' => b - b'A' + 10,
        _ => 0,
    }
}

/// Lee el `\stylesheet` aparte para saber qué estilos son títulos (`\sN ... heading N;`).
fn estilos_de_titulo(b: &[u8]) -> Vec<(i32, u8)> {
    let mut v = Vec::new();
    let Some(i) = b.windows(11).position(|w| w == b"\\stylesheet") else {
        return v;
    };
    let fin = (i + 200_000).min(b.len());
    let s = String::from_utf8_lossy(&b[i..fin]);
    for grupo in s.split('{').skip(1).take(2000) {
        let Some(p) = grupo.find("\\s") else { continue };
        let num: String = grupo[p + 2..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let Ok(n) = num.parse::<i32>() else { continue };
        let nombre = grupo
            .rsplit(['\\', ' '])
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches([';', '}'])
            .to_ascii_lowercase();
        let nombre_completo = grupo.to_ascii_lowercase();
        if let Some(k) = nombre_completo
            .find("heading ")
            .or_else(|| nombre_completo.find("título "))
        {
            let d = nombre_completo[k..]
                .split_whitespace()
                .nth(1)
                .and_then(|x| x.trim_end_matches([';', '}']).parse::<u8>().ok());
            if let Some(d) = d.filter(|d| (1..=6).contains(d)) {
                v.push((n, d));
            }
        }
        let _ = nombre;
    }
    v
}

/// RTF a documento de flujo.
pub fn rtf_a_doc(b: &[u8]) -> Result<Doc, String> {
    if !b.trim_ascii_start().starts_with(b"{\\rtf") {
        return Err("no es un RTF".into());
    }
    let b = &b[..b.len().min(MAX_RTF)];
    let mut l = Lector::nuevo();
    l.estilos_titulo = estilos_de_titulo(b);
    let mut i = 0usize;
    while i < b.len() {
        let c = b[i];
        match c {
            b'{' => {
                l.abrir();
                i += 1;
            }
            b'}' => {
                l.cerrar();
                i += 1;
            }
            b'\\' => {
                i += 1;
                let Some(&s) = b.get(i) else { break };
                if s.is_ascii_alphabetic() {
                    let ini = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() && i - ini < 32 {
                        i += 1;
                    }
                    let palabra = std::str::from_utf8(&b[ini..i]).unwrap_or("").to_string();
                    let mut num: Option<i32> = None;
                    let ini_n = i;
                    if i < b.len() && (b[i] == b'-' || b[i].is_ascii_digit()) {
                        i += 1;
                        while i < b.len() && b[i].is_ascii_digit() && i - ini_n < 11 {
                            i += 1;
                        }
                        num = std::str::from_utf8(&b[ini_n..i])
                            .ok()
                            .and_then(|s| s.parse::<i64>().ok())
                            .map(|x| x.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
                    }
                    if i < b.len() && b[i] == b' ' {
                        i += 1;
                    }
                    if palabra == "bin" {
                        let n = num.unwrap_or(0).max(0) as usize;
                        let fin = (i + n).min(b.len());
                        if l.est().destino == Destino::Imagen
                            && let Some(im) = l.imagen.as_mut()
                        {
                            im.bin.extend_from_slice(&b[i..fin]);
                        }
                        i = fin;
                        continue;
                    }
                    // Un destino opcional que no se conoce: se salta entero.
                    if l.est().opcional {
                        l.st().opcional = false;
                        let conocido = matches!(
                            palabra.as_str(),
                            "shppict"
                                | "fldinst"
                                | "pict"
                                | "listtext"
                                | "result"
                                | "shpinst"
                                | "picprop"
                                | "bkmkstart"
                                | "bkmkend"
                                | "pgdsctbl"
                                | "title"
                        );
                        if !conocido {
                            l.st().destino = Destino::Saltar;
                            continue;
                        }
                    }
                    if l.saltar_uc > 0 && palabra != "u" {
                        // Una palabra de control cuenta como un carácter de reserva.
                        l.saltar_uc -= 1;
                        continue;
                    }
                    l.palabra(&palabra, num);
                } else {
                    i += 1;
                    match s {
                        b'\'' => {
                            let h = b
                                .get(i..i + 2)
                                .filter(|h| h.iter().all(|c| c.is_ascii_hexdigit()));
                            if let Some(h) = h {
                                let v = (hexv(h[0]) << 4) | hexv(h[1]);
                                i += 2;
                                if l.est().destino == Destino::Fuentes {
                                    // Nombres de fuente con bytes: se ignoran para el nombre.
                                    continue;
                                }
                                l.byte(v);
                            }
                        }
                        b'*' => l.st().opcional = true,
                        b'~' => l.unicode_sin_saltar('\u{a0}'),
                        b'_' => l.unicode_sin_saltar('\u{2011}'),
                        b'-' => {}
                        b'\\' | b'{' | b'}' => l.byte(s),
                        b'\n' | b'\r' => {
                            if !l.texto_lista {
                                l.palabra("par", None)
                            }
                        }
                        b'|' | b':' => {}
                        _ => {}
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                if l.est().destino == Destino::Colores && c == b';' {
                    let (r, g, bl) = l.color_actual;
                    let col = if r.is_none() && g.is_none() && bl.is_none() {
                        None
                    } else {
                        Some([r.unwrap_or(0), g.unwrap_or(0), bl.unwrap_or(0)])
                    };
                    if l.colores.len() < 100_000 {
                        l.colores.push(col);
                    }
                    l.color_actual = (None, None, None);
                } else {
                    l.byte(c);
                }
                i += 1;
            }
        }
    }
    l.volcar();
    if !l.linea.is_empty() {
        l.parrafo(false);
    }
    l.cerrar_tabla();
    let mut doc = Doc {
        titulo: Some(l.titulo.trim().to_string()).filter(|t| !t.is_empty()),
        ..Default::default()
    };
    let mut pg = l.pagina.clone();
    pg.cabecera = std::mem::take(&mut l.cabecera);
    pg.pie = std::mem::take(&mut l.pie);
    doc.pagina = pg;
    doc.car = EstiloCar {
        fuente: l
            .fuente(-1)
            .map(|f| f.nombre.clone())
            .filter(|n| !n.is_empty()),
        tam: Some(12.0),
        ..Default::default()
    };
    doc.bloques = std::mem::take(&mut l.cuerpo);
    Ok(doc)
}

impl Lector {
    fn unicode_sin_saltar(&mut self, c: char) {
        self.volcar();
        let (e, _) = self.car_actual();
        self.texto(&c.to_string(), e);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn texto(d: &Doc) -> String {
        d.bloques
            .iter()
            .filter_map(|b| {
                if let Bloque::Parrafo(p) = b {
                    Some(p.texto())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("|")
    }

    #[test]
    fn basico() {
        let d = rtf_a_doc(br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Arial;}{\f1\fcharset2 Symbol;}}{\colortbl;\red255\green0\blue0;}\pard\qc\b Hola\b0  {\cf1 rojo} caf\'e9 \u8364?.\par\pard {\f1\'b7}\tab x\par}").unwrap();
        assert_eq!(texto(&d), "Hola rojo caf\u{e9} \u{20ac}.|\u{2022}\tx");
        let Bloque::Parrafo(p) = &d.bloques[0] else {
            panic!()
        };
        assert_eq!(p.estilo.alineacion, Some(Alineacion::Centro));
        assert!(p.contenido.iter().any(
            |l| matches!(l, Linea::Texto(t, e) if t == "rojo" && e.color == Some([255, 0, 0]))
        ));
    }

    #[test]
    fn tabla() {
        let d = rtf_a_doc(br"{\rtf1\ansi\trowd\cellx2000\cellx4000\intbl a\cell b\cell\row\trowd\cellx4000\intbl c\cell\row\pard fin\par}").unwrap();
        let Bloque::Tabla(t) = &d.bloques[0] else {
            panic!("{:?}", d.bloques)
        };
        assert_eq!(t.anchos.len(), 2);
        assert_eq!(t.filas[1].celdas[0].columnas, 2);
    }

    #[test]
    fn cortado_no_entra_en_panico() {
        let base: &[u8] = br#"{\rtf1\ansi{\fonttbl{\f0\fcharset128 MS;}}{\colortbl;\red1;}\trowd\clbrdrt\brdrs\cellx100\intbl{\field{\*\fldinst HYPERLINK ""x""}{\fldrslt a}}\cell\row{\pict\pngblip\picw10 89504e47}\u-200?\'8\bin99999 "#;
        for n in 0..base.len() {
            let _ = rtf_a_doc(&base[..n]);
        }
        let mut hondo = b"{\\rtf1".to_vec();
        hondo.extend(std::iter::repeat_n(b'{', 100_000));
        let _ = rtf_a_doc(&hondo);
    }
}
