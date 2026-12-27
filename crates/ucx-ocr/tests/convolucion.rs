//! El parche de `vendor/rten-gemm` (copiar de golpe los píxeles seguidos al preparar una convolución)
//! da lo mismo que la convolución hecha a mano, con y sin relleno, con paso 1 y 2 y con anchos que no
//! son múltiplos del registro.

use rten_gemm::{ColOffsets, GemmExecutor, GemmInputA, GemmInputB, GemmUninitOptions, Im2Col, RowOffsets};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

/// La matriz virtual de `im2col` (como la monta `rten`): núcleo 3 × 3, relleno y paso dados.
fn im2col(img: &NdTensor<f32, 3>, relleno: i32, paso: i32, multiplo_col: usize, multiplo_fila: usize) -> (Im2Col<'_, f32>, usize, usize) {
    let [c, h, w] = img.shape();
    let (salto_c, salto_h) = ((h * w) as i32, w as i32);
    let fuera = |n: usize| ((n as i32 + 2 * relleno - 3) / paso + 1) as usize;
    let (oh, ow) = (fuera(h), fuera(w));
    let (max_y, max_x) = ((h as i32 - 1) * salto_h, w as i32 - 1);
    let mut filas = RowOffsets { chan: vec![], y: vec![], x: vec![] };
    for k in 0..c * 9 {
        filas.chan.push((k / 9) as i32 * salto_c);
        filas.y.push((k % 9 / 3) as i32 * salto_h);
        filas.x.push((k % 3) as i32);
    }
    while filas.chan.len() % multiplo_fila != 0 {
        filas.chan.push(0);
        filas.y.push(max_y + 1);
        filas.x.push(max_x + 1);
    }
    let mut cols = ColOffsets { y: vec![], x: vec![] };
    for k in 0..(oh * ow).next_multiple_of(multiplo_col) {
        cols.y.push(((k / ow) as i32 * paso - relleno) * salto_h);
        cols.x.push((k % ow) as i32 * paso - relleno);
    }
    (Im2Col { image: img.view(), row_offsets: filas, col_offsets: cols, n_cols: oh * ow, n_rows: c * 9, max_y_offset: max_y, max_x_offset: max_x }, oh, ow)
}

#[test]
fn la_convolucion_rapida_da_lo_mismo_que_a_mano() {
    let gemm = GemmExecutor::<f32, f32, f32>::default();
    for (c, h, w) in [(1, 3, 3), (2, 5, 17), (3, 8, 64), (4, 7, 100), (2, 4, 33)] {
        let img = NdTensor::from_fn([c, h, w], |[a, y, x]| ((a * 31 + y * 17 + x * 7) % 23) as f32 - 11.0);
        let m = 5;
        let nucleo = NdTensor::from_fn([m, c * 9], |[i, k]| ((i * 13 + k * 5) % 7) as f32 - 3.0);
        for (relleno, paso) in [(0, 1), (1, 1), (1, 2), (0, 2)] {
            let (b, oh, ow) = im2col(&img, relleno, paso, gemm.im2col_col_count_step(), gemm.im2col_row_count_step());
            let mut sale = NdTensor::<f32, 2>::uninit([m, oh * ow]);
            let sale = gemm.gemm_uninit(sale.data_mut().unwrap(), GemmInputA::Unpacked(nucleo.view()), GemmInputB::Im2Col(&b), GemmUninitOptions::default()).unwrap();
            for i in 0..m {
                for y in 0..oh {
                    for x in 0..ow {
                        let mut s = 0.0;
                        for k in 0..c * 9 {
                            let (py, px) = ((y as i32 * paso - relleno) + (k % 9 / 3) as i32, (x as i32 * paso - relleno) + (k % 3) as i32);
                            if py >= 0 && px >= 0 && py < h as i32 && px < w as i32 {
                                s += nucleo[[i, k]] * img[[k / 9, py as usize, px as usize]];
                            }
                        }
                        assert_eq!(sale[i * oh * ow + y * ow + x], s, "{c}×{h}×{w}, relleno {relleno}, paso {paso}, ({i}, {y}, {x})");
                    }
                }
            }
        }
    }
}
