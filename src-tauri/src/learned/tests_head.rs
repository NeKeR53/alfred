//! La tête apprise (`crates/laya-tete`), essayée d’ici : `cargo test` ne lance pas les essais d’une dépendance.

use super::head::*;
use super::vega;

#[test]
fn eigen_decomposes_a_symmetric_matrix() {
    let n = 7;
    let mut a = vec![vec![0f64; n]; n];
    for i in 0..n {
        for j in 0..=i {
            let value = ((i * 7 + j * 3) % 11) as f64 - 5.0 + if i == j { 2.0 } else { 0.0 };
            a[i][j] = value;
            a[j][i] = value;
        }
    }
    let (values, vectors) = symmetric_eigen(a.clone());
    for axis in 0..n {
        for i in 0..n {
            let av: f64 = (0..n).map(|j| a[i][j] * vectors[j][axis]).sum();
            assert!((av - values[axis] * vectors[i][axis]).abs() < 1e-9, "A v ≠ λ v");
        }
        for other in 0..n {
            let dot: f64 = (0..n).map(|i| vectors[i][axis] * vectors[i][other]).sum();
            assert!((dot - if axis == other { 1.0 } else { 0.0 }).abs() < 1e-9, "vecteurs non orthonormés");
        }
    }
    assert!(values.windows(2).all(|pair| pair[0] >= pair[1]));
}

#[test]
fn a_head_learns_separable_classes() {
    let labels: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
    let mut x = Vec::new();
    let mut y = Vec::new();
    for i in 0..30 {
        let class = i % 3;
        let mut row = vec![0f32; 12];
        row[class * 4] = 1.0 + (i as f32) * 0.01;
        row[11] = (i as f32 * 0.37).sin();
        x.push(row);
        y.push(class);
    }
    let weights = vec![1.0; x.len()];
    let head = Head::fit(&labels, &x, &y, &weights).unwrap();
    for (row, class) in x.iter().zip(&y) {
        assert_eq!(vega::argmax(&head.predict(row).unwrap()), *class);
    }
    let judged = judge_unseen(&labels, &x, &y, &weights, 5, 3).unwrap().unwrap();
    assert_eq!(judged.len(), 30);
    assert!(judged.iter().filter(|judged| vega::argmax(&judged.probs) == y[judged.index] && judged.near[y[judged.index]] > 2.5).count() > 27);
    for (row, class) in x.iter().zip(&y) {
        let near = head.neighbors(row).unwrap();
        assert_eq!((near[*class], near.iter().sum::<usize>()), (NEIGHBORS, NEIGHBORS), "les plus proches sont du même avis");
    }
}
