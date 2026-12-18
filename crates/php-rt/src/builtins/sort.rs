use std::cmp::Ordering;

use crate::{Key, Result, Value};

pub type Entry = (Key, Value);

type Compare<'a, T> = dyn FnMut(&T, &T) -> crate::BoxFuture<'static, Result<Ordering>> + Send + 'a;

struct ZendSorter<'a, T> {
    items: Vec<(usize, T)>,
    compare: Box<Compare<'a, T>>,
}

impl<T: Clone + Send> ZendSorter<'_, T> {
    async fn greater(&mut self, a: usize, b: usize) -> Result<bool> {
        let order = (self.compare)(&self.items[a].1, &self.items[b].1).await?;
        Ok(match order {
            Ordering::Greater => true,
            Ordering::Less => false,
            Ordering::Equal => self.items[a].0 > self.items[b].0,
        })
    }

    async fn sort2(&mut self, a: usize, b: usize) -> Result<()> {
        if self.greater(a, b).await? {
            self.items.swap(a, b);
        }
        Ok(())
    }

    async fn sort3(&mut self, a: usize, b: usize, c: usize) -> Result<()> {
        if !self.greater(a, b).await? {
            if !self.greater(b, c).await? {
                return Ok(());
            }
            self.items.swap(b, c);
            if self.greater(a, b).await? {
                self.items.swap(a, b);
            }
            return Ok(());
        }
        if !self.greater(c, b).await? {
            self.items.swap(a, c);
            return Ok(());
        }
        self.items.swap(a, b);
        if self.greater(b, c).await? {
            self.items.swap(b, c);
        }
        Ok(())
    }

    async fn sort4(&mut self, a: usize, b: usize, c: usize, d: usize) -> Result<()> {
        self.sort3(a, b, c).await?;
        if self.greater(c, d).await? {
            self.items.swap(c, d);
            if self.greater(b, c).await? {
                self.items.swap(b, c);
                if self.greater(a, b).await? {
                    self.items.swap(a, b);
                }
            }
        }
        Ok(())
    }

    async fn sort5(&mut self, a: usize, b: usize, c: usize, d: usize, e: usize) -> Result<()> {
        self.sort4(a, b, c, d).await?;
        if self.greater(d, e).await? {
            self.items.swap(d, e);
            if self.greater(c, d).await? {
                self.items.swap(c, d);
                if self.greater(b, c).await? {
                    self.items.swap(b, c);
                    if self.greater(a, b).await? {
                        self.items.swap(a, b);
                    }
                }
            }
        }
        Ok(())
    }

    async fn rotate_in(&mut self, i: usize, j: usize) {
        let mut k = i;
        while k > j {
            self.items.swap(k, k - 1);
            k -= 1;
        }
    }

    async fn insert_sort(&mut self, start: usize, count: usize) -> Result<()> {
        match count {
            0 | 1 => Ok(()),
            2 => self.sort2(start, start + 1).await,
            3 => self.sort3(start, start + 1, start + 2).await,
            4 => self.sort4(start, start + 1, start + 2, start + 3).await,
            5 => self.sort5(start, start + 1, start + 2, start + 3, start + 4).await,
            _ => {
                let end = start + count;
                let sentry = start + 6;
                for i in start + 1..sentry {
                    let mut j = i - 1;
                    if !self.greater(j, i).await? {
                        continue;
                    }
                    while j != start {
                        j -= 1;
                        if !self.greater(j, i).await? {
                            j += 1;
                            break;
                        }
                    }
                    self.rotate_in(i, j).await;
                }
                for i in sentry..end {
                    let mut j = i - 1;
                    if !self.greater(j, i).await? {
                        continue;
                    }
                    loop {
                        j -= 2;
                        if !self.greater(j, i).await? {
                            j += 1;
                            if !self.greater(j, i).await? {
                                j += 1;
                            }
                            break;
                        }
                        if j == start {
                            break;
                        }
                        if j == start + 1 {
                            j -= 1;
                            if self.greater(i, j).await? {
                                j += 1;
                            }
                            break;
                        }
                    }
                    self.rotate_in(i, j).await;
                }
                Ok(())
            }
        }
    }

    fn sort(&mut self, mut start: usize, mut count: usize) -> crate::BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            loop {
                if count <= 16 {
                    return self.insert_sort(start, count).await;
                }
                let end = start + count;
                let offset = count >> 1;
                let pivot = start + offset;
                if count >> 10 != 0 {
                    let delta = offset >> 1;
                    self.sort5(start, start + delta, pivot, pivot + delta, end - 1).await?;
                } else {
                    self.sort3(start, pivot, end - 1).await?;
                }
                self.items.swap(start + 1, pivot);
                let pivot = start + 1;
                let mut i = pivot + 1;
                let mut j = end - 1;
                'partition: loop {
                    while self.greater(pivot, i).await? {
                        i += 1;
                        if i == j {
                            break 'partition;
                        }
                    }
                    j -= 1;
                    if j == i {
                        break 'partition;
                    }
                    while self.greater(j, pivot).await? {
                        j -= 1;
                        if j == i {
                            break 'partition;
                        }
                    }
                    self.items.swap(i, j);
                    i += 1;
                    if i == j {
                        break 'partition;
                    }
                }
                self.items.swap(pivot, i - 1);
                if (i - 1) - start < end - i {
                    self.sort(start, i - start - 1).await?;
                    start = i;
                    count = end - i;
                } else {
                    self.sort(i, end - i).await?;
                    count = i - start - 1;
                }
            }
        })
    }
}

pub async fn zend_sort_async<'a, T: Clone + Send>(items: Vec<T>, compare: Box<Compare<'a, T>>) -> Result<Vec<T>> {
    let count = items.len();
    let mut sorter = ZendSorter { items: items.into_iter().enumerate().collect(), compare };
    sorter.sort(0, count).await?;
    Ok(sorter.items.into_iter().map(|(_, item)| item).collect())
}

pub fn stable_sort<T: Clone + Send>(items: Vec<T>, mut compare: impl FnMut(&T, &T) -> Result<Ordering> + Send) -> Result<Vec<T>> {
    let compare: Box<Compare<'_, T>> = Box::new(move |a: &T, b: &T| {
        let result = compare(a, b);
        Box::pin(async move { result })
    });
    crate::class::block_on(zend_sort_async(items, compare))
}

pub async fn stable_sort_async<T: Clone + Send + 'static, F>(items: Vec<T>, compare: F) -> Result<Vec<T>>
where
    F: Fn(T, T) -> crate::BoxFuture<'static, Result<Ordering>> + Send,
{
    let compare: Box<Compare<'_, T>> = Box::new(move |a: &T, b: &T| compare(a.clone(), b.clone()));
    zend_sort_async(items, compare).await
}

pub fn natural_compare(a: &str, b: &str, fold_case: bool) -> Ordering {
    let (a, b) = if fold_case { (a.to_ascii_lowercase(), b.to_ascii_lowercase()) } else { (a.into(), b.into()) };
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < x.len() && x[i].is_ascii_digit() {
                i += 1;
            }
            while j < y.len() && y[j].is_ascii_digit() {
                j += 1;
            }
            let (dx, dy) = (trim_zeros(&x[si..i]), trim_zeros(&y[sj..j]));
            match dx.len().cmp(&dy.len()).then_with(|| dx.cmp(dy)) {
                Ordering::Equal => continue,
                other => return other,
            }
        }
        match x[i].cmp(&y[j]) {
            Ordering::Equal => {
                i += 1;
                j += 1;
            }
            other => return other,
        }
    }
    (x.len() - i).cmp(&(y.len() - j))
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let start = digits.iter().position(|d| *d != b'0').unwrap_or(digits.len());
    &digits[start..]
}

pub fn flag_compare(a: &Value, b: &Value, flags: i64) -> Ordering {
    let fold = flags & 8 != 0;
    match flags & !8 {
        1 => a.to_float().partial_cmp(&b.to_float()).unwrap_or(Ordering::Equal),
        2 | 5 if fold => a.to_php_string().to_ascii_lowercase().cmp(&b.to_php_string().to_ascii_lowercase()),
        2 | 5 => a.to_php_string().cmp(&b.to_php_string()),
        6 => natural_compare(&a.to_php_string(), &b.to_php_string(), fold),
        _ => a.compare(b).unwrap_or(Ordering::Greater),
    }
}
