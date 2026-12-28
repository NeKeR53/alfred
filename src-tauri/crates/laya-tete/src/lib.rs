//! La tête apprise de Laya 0.5 (`vegaml.ttt.TTTHead`) : une ACP puis une régression logistique sur les traits figés du
//! lecteur, apprises sur les exemples d’une décision. Une matrice-vecteur par décision.
//!
//! Comme le paquet : standardisation, ACP à `k = min(128, n − 1)` axes, logistique multinomiale par 400 pas de
//! gradient (pas 1, L2 0,01), validation croisée stratifiée à 5 plis. Écarts voulus : l’ACP passe par la matrice de
//! Gram (n × n) plutôt que par une SVD de n × 6 144 (même sous-espace, signes des axes indifférents) ; les plis sont
//! tirés par un mélange déterministe à nous (pas le générateur de numpy) ; chaque exemple a un poids (1 par défaut, plus
//! pour une correction d’Alexandre), appliqué au gradient de la logistique.
//!
//! Une caisse à part, parce que ce calcul est très lent sans optimisation : en développement et dans les
//! essais, Cargo n’optimise que les dépendances (`[profile.dev.package."*"]`).

use serde::{Deserialize, Serialize};

pub const PCA_AXES: usize = 128;
/// Au-delà, les axes se calculent sur autant d’exemples répartis : la matrice de Gram de milliers de lignes prendrait
/// des heures. La logistique et les voisins gardent tous les exemples.
const PCA_ROWS: usize = 1_200;
const L2: f32 = 1e-2;
const ITERATIONS: usize = 400;
const STEP: f32 = 1.0;

/// Le réglage d’un apprentissage. Par défaut, celui des têtes apprises sur le poste.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub axes: usize,
    /// Exemples au plus pour calculer les axes, répartis sur tous.
    pub axes_rows: usize,
    pub l2: f32,
    pub iterations: usize,
}

impl Default for Shape {
    fn default() -> Self {
        Self { axes: PCA_AXES, axes_rows: PCA_ROWS, l2: L2, iterations: ITERATIONS }
    }
}

/// Une tête apprise, prête à servir. **Repliée** ([`Head::folded`]) : `axes` vaut 0, `w` va droit des traits réduits
/// (`(x − mu) / sd`) aux options, `[largeur][options]`, et les axes, les voisins et leurs champs sont vides.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Head {
    pub labels: Vec<String>,
    pub width: usize,
    pub axes: usize,
    pub mu: Vec<f32>,
    pub sd: Vec<f32>,
    pub c: Vec<f32>,
    /// `[largeur][axes]`, à plat.
    pub p: Vec<f32>,
    pub s: Vec<f32>,
    /// `[axes][options]`, à plat.
    pub w: Vec<f32>,
    pub b: Vec<f32>,
    /// Les exemples appris, pour demander l’avis des plus proches : `[n][axes]`, chacun de longueur 1, et leur option.
    pub near: Vec<f32>,
    pub near_of: Vec<usize>,
}

/// Exemples les plus proches dont l’avis compte.
pub const NEIGHBORS: usize = 5;

/// Ramène un vecteur à la longueur 1.
fn unit(row: &mut [f32]) {
    let norm = row.iter().map(|value| value * value).sum::<f32>().sqrt().max(1e-12);
    row.iter_mut().for_each(|value| *value /= norm);
}

fn softmax_rows(z: &mut [f32], columns: usize) {
    for row in z.chunks_exact_mut(columns) {
        let max = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let mut sum = 0.0;
        for value in row.iter_mut() {
            *value = (*value - max).exp();
            sum += *value;
        }
        for value in row.iter_mut() {
            *value /= sum;
        }
    }
}

/// Logistique multinomiale par descente de gradient, depuis zéro (`_fit`). `z` : `[n][k]`.
fn logistic(z: &[f32], n: usize, k: usize, y: &[usize], weights: &[f32], classes: usize, shape: Shape) -> (Vec<f32>, Vec<f32>) {
    let mut w = vec![0f32; k * classes];
    let mut b = vec![0f32; classes];
    let mean_weight = weights.iter().sum::<f32>() / n.max(1) as f32;
    let scale: Vec<f32> = weights.iter().map(|weight| weight / mean_weight.max(1e-12) / n as f32).collect();
    let mut logits = vec![0f32; n * classes];
    let mut gradient = vec![0f32; k * classes];
    for _ in 0..shape.iterations {
        for i in 0..n {
            let row = &z[i * k..(i + 1) * k];
            let out = &mut logits[i * classes..(i + 1) * classes];
            out.copy_from_slice(&b);
            for (j, value) in row.iter().enumerate() {
                if *value != 0.0 {
                    for (o, weight) in out.iter_mut().zip(&w[j * classes..(j + 1) * classes]) {
                        *o += value * weight;
                    }
                }
            }
        }
        softmax_rows(&mut logits, classes);
        // G = (P − Y) · poids / n
        for i in 0..n {
            logits[i * classes + y[i]] -= 1.0;
            for value in &mut logits[i * classes..(i + 1) * classes] {
                *value *= scale[i];
            }
        }
        gradient.fill(0.0);
        for i in 0..n {
            let g = &logits[i * classes..(i + 1) * classes];
            for (j, value) in z[i * k..(i + 1) * k].iter().enumerate() {
                for (out, gv) in gradient[j * classes..(j + 1) * classes].iter_mut().zip(g) {
                    *out += value * gv;
                }
            }
        }
        for (weight, grad) in w.iter_mut().zip(&gradient) {
            *weight -= STEP * (grad + shape.l2 * *weight);
        }
        for class in 0..classes {
            b[class] -= STEP * (0..n).map(|i| logits[i * classes + class]).sum::<f32>();
        }
    }
    (w, b)
}

impl Head {
    /// Apprend une tête sur `x` (`[n][largeur]`), les indices d’option `y` et leurs poids.
    pub fn fit(labels: &[String], x: &[Vec<f32>], y: &[usize], weights: &[f32]) -> Result<Self, String> {
        Self::fit_with(labels, x, y, weights, Shape::default())
    }

    /// [`Head::fit`] avec un autre réglage.
    pub fn fit_with(labels: &[String], x: &[Vec<f32>], y: &[usize], weights: &[f32], shape: Shape) -> Result<Self, String> {
        let n = x.len();
        let width = x.first().map_or(0, Vec::len);
        if n < 2 || width == 0 || y.len() != n || weights.len() != n || x.iter().any(|row| row.len() != width) {
            return Err("exemples insuffisants ou de tailles différentes".into());
        }
        if y.iter().any(|label| *label >= labels.len()) {
            return Err("un exemple porte une option inconnue".into());
        }
        // Standardisation (écart type de population, + 1e-6).
        let mut mu = vec![0f64; width];
        for row in x {
            for (m, v) in mu.iter_mut().zip(row) {
                *m += f64::from(*v);
            }
        }
        mu.iter_mut().for_each(|m| *m /= n as f64);
        let mut var = vec![0f64; width];
        for row in x {
            for ((acc, v), m) in var.iter_mut().zip(row).zip(&mu) {
                let d = f64::from(*v) - m;
                *acc += d * d;
            }
        }
        let sd: Vec<f32> = var.iter().map(|v| ((v / n as f64).sqrt() + 1e-6) as f32).collect();
        let mu: Vec<f32> = mu.iter().map(|m| *m as f32).collect();
        let z: Vec<Vec<f32>> = x.iter().map(|row| row.iter().zip(&mu).zip(&sd).map(|((v, m), s)| (v - m) / s).collect()).collect();
        let mut c = vec![0f64; width];
        for row in &z {
            for (acc, v) in c.iter_mut().zip(row) {
                *acc += f64::from(*v);
            }
        }
        let c: Vec<f32> = c.iter().map(|v| (*v / n as f64) as f32).collect();
        let zc: Vec<Vec<f64>> = z.iter().map(|row| row.iter().zip(&c).map(|(v, m)| f64::from(v - m)).collect()).collect();
        // ACP par la matrice de Gram : Zc Zcᵀ = U Λ Uᵀ ; projection Zp = U √Λ ; axes P = Zcᵀ U / √Λ.
        let rows = n.min(shape.axes_rows);
        let sample: Vec<&Vec<f64>> = (0..rows).map(|row| &zc[row * n / rows]).collect();
        let mut gram = vec![vec![0f64; rows]; rows];
        for i in 0..rows {
            for j in 0..=i {
                let dot: f64 = sample[i].iter().zip(sample[j]).map(|(a, b)| a * b).sum();
                gram[i][j] = dot;
                gram[j][i] = dot;
            }
        }
        let (values, vectors) = symmetric_eigen(gram);
        let axes = shape.axes.min((rows.min(width) - 1).max(2)).min(rows);
        let top = values.iter().copied().fold(0.0f64, f64::max).max(1e-300);
        let mut zp = vec![0f32; n * axes];
        let mut p = vec![0f32; width * axes];
        for axis in 0..axes {
            let lambda = values[axis].max(0.0);
            let sigma = lambda.sqrt();
            if rows == n {
                for i in 0..n {
                    zp[i * axes + axis] = (sigma * vectors[i][axis]) as f32;
                }
            }
            // Un axe sans variance ne porte rien : sa colonne reste nulle (sa logistique aussi).
            if lambda > top * 1e-12 {
                for (dim, out) in (0..width).map(|dim| (dim, dim * axes + axis)) {
                    let projected: f64 = (0..rows).map(|i| sample[i][dim] * vectors[i][axis]).sum::<f64>() / sigma;
                    p[out] = projected as f32;
                }
            }
        }
        // Échantillon : chaque exemple se projette sur les axes.
        if rows < n {
            for (row, out) in zc.iter().zip(zp.chunks_exact_mut(axes)) {
                for (value, weights) in row.iter().zip(p.chunks_exact(axes)) {
                    for (o, weight) in out.iter_mut().zip(weights) {
                        *o += (*value as f32) * weight;
                    }
                }
            }
        }
        let mut near = zp.clone();
        near.chunks_exact_mut(axes).for_each(unit);
        let mut s = vec![0f32; axes];
        for axis in 0..axes {
            let mean = (0..n).map(|i| f64::from(zp[i * axes + axis])).sum::<f64>() / n as f64;
            let var = (0..n).map(|i| (f64::from(zp[i * axes + axis]) - mean).powi(2)).sum::<f64>() / n as f64;
            s[axis] = (var.sqrt() + 1e-6) as f32;
        }
        for i in 0..n {
            for axis in 0..axes {
                zp[i * axes + axis] /= s[axis];
            }
        }
        let (w, b) = logistic(&zp, n, axes, y, weights, labels.len(), shape);
        Ok(Self { labels: labels.to_vec(), width, axes, mu, sd, c, p, s, w, b, near, near_of: y.to_vec() })
    }

    /// La même tête, en une seule matrice : mêmes probabilités, sans les axes ni les voisins, et bien plus petite.
    pub fn folded(&self) -> Self {
        if self.axes == 0 {
            return self.clone();
        }
        let classes = self.labels.len();
        let mut w = vec![0f32; self.width * classes];
        for (row, out) in self.p.chunks_exact(self.axes).zip(w.chunks_exact_mut(classes)) {
            for ((axis, s), weights) in row.iter().zip(&self.s).zip(self.w.chunks_exact(classes)) {
                let along = axis / s;
                out.iter_mut().zip(weights).for_each(|(o, weight)| *o += along * weight);
            }
        }
        // Le second centrage (`c`) entre dans le biais.
        let mut b = self.b.clone();
        for (c, weights) in self.c.iter().zip(w.chunks_exact(classes)) {
            b.iter_mut().zip(weights).for_each(|(o, weight)| *o -= c * weight);
        }
        Self { labels: self.labels.clone(), width: self.width, axes: 0, mu: self.mu.clone(), sd: self.sd.clone(), c: Vec::new(), p: Vec::new(), s: Vec::new(), w, b, near: Vec::new(), near_of: Vec::new() }
    }

    /// Les traits réduits : `(x − mu) / sd`. Deux lectures se comparent ainsi, sans le fond commun à toutes.
    pub fn scaled(&self, x: &[f32]) -> Result<Vec<f32>, String> {
        if x.len() != self.width {
            return Err("traits de taille inattendue pour cette tête".into());
        }
        Ok(x.iter().zip(&self.mu).zip(&self.sd).map(|((v, m), s)| (v - m) / s).collect())
    }

    /// Les traits sur les axes de la tête.
    fn project(&self, x: &[f32]) -> Result<Vec<f32>, String> {
        if x.len() != self.width {
            return Err("traits de taille inattendue pour cette tête".into());
        }
        let z: Vec<f32> = x.iter().zip(&self.mu).zip(&self.sd).zip(&self.c).map(|(((v, m), s), c)| (v - m) / s - c).collect();
        let mut zp = vec![0f32; self.axes];
        for (dim, value) in z.iter().enumerate() {
            if *value != 0.0 {
                for (out, axis) in zp.iter_mut().zip(&self.p[dim * self.axes..(dim + 1) * self.axes]) {
                    *out += value * axis;
                }
            }
        }
        Ok(zp)
    }

    /// Parmi les [`NEIGHBORS`] exemples les plus proches de `x`, combien portent chaque option.
    /// Une tête repliée n’en a pas : aucun avis.
    pub fn neighbors(&self, x: &[f32]) -> Result<Vec<usize>, String> {
        if self.near.is_empty() {
            return Ok(vec![0; self.labels.len()]);
        }
        let mut at = self.project(x)?;
        unit(&mut at);
        let mut near: Vec<(f32, usize)> =
            self.near.chunks_exact(self.axes).zip(&self.near_of).map(|(row, of)| (row.iter().zip(&at).map(|(a, b)| a * b).sum(), *of)).collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut counts = vec![0; self.labels.len()];
        near.iter().take(NEIGHBORS).for_each(|(_, of)| counts[*of] += 1);
        Ok(counts)
    }

    /// Probabilités de chaque option, dans l’ordre de `labels`.
    pub fn predict(&self, x: &[f32]) -> Result<Vec<f64>, String> {
        let classes = self.labels.len();
        let (values, scale) = if self.axes == 0 { (self.scaled(x)?, &[][..]) } else { (self.project(x)?, &self.s[..]) };
        let mut logits = self.b.clone();
        for (axis, value) in values.iter().enumerate() {
            let value = value / scale.get(axis).copied().unwrap_or(1.0);
            for (o, weight) in logits.iter_mut().zip(&self.w[axis * classes..(axis + 1) * classes]) {
                *o += value * weight;
            }
        }
        softmax_rows(&mut logits, classes);
        Ok(logits.into_iter().map(f64::from).collect())
    }
}

/// Mélange déterministe (SplitMix64, graine fixe) : les mêmes exemples donnent toujours les mêmes plis.
fn shuffled(len: usize, seed: u64) -> Vec<usize> {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let mut order: Vec<usize> = (0..len).collect();
    for i in (1..len).rev() {
        let j = (next() % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
    order
}

/// Un exemple jugé par des têtes qui ne l’ont pas vu.
#[derive(Clone, Debug, PartialEq)]
pub struct Judged {
    pub index: usize,
    pub probs: Vec<f64>,
    /// Combien de ses plus proches portent chaque option ([`Head::neighbors`]).
    pub near: Vec<f64>,
}

/// Juge chaque exemple sans l’avoir vu (validation croisée stratifiée), en moyenne de `draws` tirages des plis. `None` s’il
/// y a trop peu d’exemples pour juger ; un choix de moins de `folds` exemples n’est pas jugé.
pub fn judge_unseen(labels: &[String], x: &[Vec<f32>], y: &[usize], weights: &[f32], folds: usize, draws: u64) -> Result<Option<Vec<Judged>>, String> {
    let mut by_class: Vec<Vec<usize>> = vec![Vec::new(); labels.len()];
    for (index, label) in y.iter().enumerate() {
        by_class[*label].push(index);
    }
    let kept: Vec<usize> = (0..labels.len()).filter(|class| by_class[*class].len() >= folds).collect();
    if y.len() < 2 * folds || kept.len() < 2 || draws == 0 {
        return Ok(None);
    }
    // Par exemple : ses probabilités, puis l’avis de ses voisins.
    let draw = |draw: u64| -> Result<Vec<Vec<f64>>, String> {
        let mut fold_of = vec![usize::MAX; y.len()];
        for class in &kept {
            let members = &by_class[*class];
            for (rank, member) in shuffled(members.len(), draw * 1_000 + *class as u64).into_iter().enumerate() {
                fold_of[members[member]] = rank % folds;
            }
        }
        let mut judged = vec![Vec::new(); y.len()];
        for fold in 0..folds {
            let train: Vec<usize> = (0..y.len()).filter(|i| fold_of[*i] != usize::MAX && fold_of[*i] != fold).collect();
            let head = Head::fit(
                labels,
                &train.iter().map(|i| x[*i].clone()).collect::<Vec<_>>(),
                &train.iter().map(|i| y[*i]).collect::<Vec<_>>(),
                &train.iter().map(|i| weights[*i]).collect::<Vec<_>>(),
            )?;
            for i in (0..y.len()).filter(|i| fold_of[*i] == fold) {
                judged[i] = head.predict(&x[i])?;
                judged[i].extend(head.neighbors(&x[i])?.into_iter().map(|count| count as f64));
            }
        }
        Ok(judged)
    };
    // Un fil par tirage : trois au plus (`teach`).
    let drawn: Vec<Vec<Vec<f64>>> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..draws).map(|index| scope.spawn(move || draw(index))).collect();
        running.into_iter().map(|thread| thread.join().unwrap_or_else(|_| Err("validation croisée interrompue".into()))).collect::<Result<_, _>>()
    })?;
    let mean = |i: usize, at: usize| drawn.iter().map(|judged| judged[i][at]).sum::<f64>() / draws as f64;
    let options = labels.len();
    let judged = |index: usize| Judged { index, probs: (0..options).map(|at| mean(index, at)).collect(), near: (options..2 * options).map(|at| mean(index, at)).collect() };
    Ok(Some((0..y.len()).filter(|i| kept.contains(&y[*i])).map(judged).collect()))
}

/// Valeurs et vecteurs propres d’une matrice symétrique (Householder puis QL implicite, d’après JAMA, domaine public),
/// valeurs décroissantes ; `vectors[i][axe]`.
pub fn symmetric_eigen(matrix: Vec<Vec<f64>>) -> (Vec<f64>, Vec<Vec<f64>>) {
    let n = matrix.len();
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut v = matrix;
    let mut d = vec![0f64; n];
    let mut e = vec![0f64; n];
    tred2(n, &mut v, &mut d, &mut e);
    tql2(n, &mut v, &mut d, &mut e);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|a, b| d[*b].partial_cmp(&d[*a]).unwrap_or(std::cmp::Ordering::Equal));
    let values = order.iter().map(|i| d[*i]).collect();
    let vectors = (0..n).map(|row| order.iter().map(|col| v[row][*col]).collect()).collect();
    (values, vectors)
}

fn tred2(n: usize, v: &mut [Vec<f64>], d: &mut [f64], e: &mut [f64]) {
    for j in 0..n {
        d[j] = v[n - 1][j];
    }
    for i in (1..n).rev() {
        let mut scale = 0.0;
        let mut h = 0.0;
        for value in d.iter().take(i) {
            scale += value.abs();
        }
        if scale == 0.0 {
            e[i] = d[i - 1];
            for j in 0..i {
                d[j] = v[i - 1][j];
                v[i][j] = 0.0;
                v[j][i] = 0.0;
            }
        } else {
            for value in d.iter_mut().take(i) {
                *value /= scale;
                h += *value * *value;
            }
            let mut f = d[i - 1];
            let mut g = h.sqrt();
            if f > 0.0 {
                g = -g;
            }
            e[i] = scale * g;
            h -= f * g;
            d[i - 1] = f - g;
            for value in e.iter_mut().take(i) {
                *value = 0.0;
            }
            for j in 0..i {
                f = d[j];
                v[j][i] = f;
                g = e[j] + v[j][j] * f;
                for k in (j + 1)..i {
                    g += v[k][j] * d[k];
                    e[k] += v[k][j] * f;
                }
                e[j] = g;
            }
            f = 0.0;
            for j in 0..i {
                e[j] /= h;
                f += e[j] * d[j];
            }
            let hh = f / (h + h);
            for j in 0..i {
                e[j] -= hh * d[j];
            }
            for j in 0..i {
                f = d[j];
                g = e[j];
                for k in j..i {
                    v[k][j] -= f * e[k] + g * d[k];
                }
                d[j] = v[i - 1][j];
                v[i][j] = 0.0;
            }
        }
        d[i] = h;
    }
    for i in 0..n - 1 {
        v[n - 1][i] = v[i][i];
        v[i][i] = 1.0;
        let h = d[i + 1];
        if h != 0.0 {
            for k in 0..=i {
                d[k] = v[k][i + 1] / h;
            }
            for j in 0..=i {
                let mut g = 0.0;
                for k in 0..=i {
                    g += v[k][i + 1] * v[k][j];
                }
                for k in 0..=i {
                    v[k][j] -= g * d[k];
                }
            }
        }
        for row in v.iter_mut().take(i + 1) {
            row[i + 1] = 0.0;
        }
    }
    for j in 0..n {
        d[j] = v[n - 1][j];
        v[n - 1][j] = 0.0;
    }
    v[n - 1][n - 1] = 1.0;
    e[0] = 0.0;
}

fn tql2(n: usize, v: &mut [Vec<f64>], d: &mut [f64], e: &mut [f64]) {
    for i in 1..n {
        e[i - 1] = e[i];
    }
    e[n - 1] = 0.0;
    let mut f = 0.0f64;
    let mut tst1 = 0.0f64;
    let eps = f64::EPSILON;
    for l in 0..n {
        tst1 = tst1.max(d[l].abs() + e[l].abs());
        let mut m = l;
        while m < n {
            if e[m].abs() <= eps * tst1 {
                break;
            }
            m += 1;
        }
        let m = m.min(n - 1);
        if m > l {
            let mut iterations = 0;
            loop {
                iterations += 1;
                let mut g = d[l];
                let mut p = (d[l + 1] - g) / (2.0 * e[l]);
                let mut r = p.hypot(1.0);
                if p < 0.0 {
                    r = -r;
                }
                d[l] = e[l] / (p + r);
                d[l + 1] = e[l] * (p + r);
                let dl1 = d[l + 1];
                let mut h = g - d[l];
                for value in d.iter_mut().skip(l + 2) {
                    *value -= h;
                }
                f += h;
                p = d[m];
                let mut c = 1.0;
                let mut c2 = c;
                let mut c3 = c;
                let el1 = e[l + 1];
                let mut s = 0.0;
                let mut s2 = 0.0;
                for i in (l..m).rev() {
                    c3 = c2;
                    c2 = c;
                    s2 = s;
                    g = c * e[i];
                    h = c * p;
                    r = p.hypot(e[i]);
                    e[i + 1] = s * r;
                    s = e[i] / r;
                    c = p / r;
                    p = c * d[i] - s * g;
                    d[i + 1] = h + s * (c * g + s * d[i]);
                    for row in v.iter_mut() {
                        h = row[i + 1];
                        row[i + 1] = s * row[i] + c * h;
                        row[i] = c * row[i] - s * h;
                    }
                }
                p = -s * s2 * c3 * el1 * e[l] / dl1;
                e[l] = s * p;
                d[l] = c * p;
                if e[l].abs() <= eps * tst1 || iterations > 60 {
                    break;
                }
            }
        }
        d[l] += f;
        e[l] = 0.0;
    }
}
