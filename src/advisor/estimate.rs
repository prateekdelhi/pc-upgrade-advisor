//! Predicts a benchmark score from specs: log-linear least squares fitted on parts whose score is known.
pub fn fit(rows: &[(Vec<f64>, f64)]) -> Option<Vec<f64>> {
    if rows.len() < 30 { return None; }
    let n = rows[0].0.len();
    let mut a: Vec<Vec<f64>> = (0..n).map(|i| (0..=n).map(|j| rows.iter().map(|(x, s)| x[i] * if j < n { x[j] } else { s.ln() }).sum::<f64>() + if i == j && i > 0 { 0.05 } else { 0.0 }).collect()).collect();
    for i in 0..n {
        let p = (i..n).fold(i, |b, r| if a[r][i].abs() > a[b][i].abs() { r } else { b });
        a.swap(i, p);
        if a[i][i].abs() < 1e-9 { return None; }
        for r in 0..n { if r != i { let f = a[r][i] / a[i][i]; for c in 0..=n { a[r][c] -= f * a[i][c]; } } }
    }
    Some((0..n).map(|i| a[i][n] / a[i][i]).collect())
}
pub fn predict(w: &[f64], x: &[f64]) -> f64 { w.iter().zip(x).map(|(a, b)| a * b).sum::<f64>().exp() }
