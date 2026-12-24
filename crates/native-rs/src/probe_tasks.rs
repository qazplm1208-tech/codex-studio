//! 每次仅生成一份独立的合成题；不接收自由提示词、路径、网址或会话内容。
//! 种子用于配对复核，与认证、加密和模型选择无关。评分只在本机完成。
use serde_json::{Value, json};

pub(super) const REVISION: &str = "studio-tasks-v2";

struct Numbers(u64);
impl Numbers {
    fn pick(&mut self, limit: i64) -> i64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 29) % (limit as u64)) as i64
    }
}

pub(super) struct Exercise {
    pub text: String,
    answers: [i64; 8],
}

impl Exercise {
    pub fn new(seed: u32) -> Self {
        let mut numbers = Numbers(u64::from(seed));
        let x0 = 3 + numbers.pick(21);
        let y0 = 5 + numbers.pick(23);
        let values = (0..14).map(|_| 1 + numbers.pick(14)).collect::<Vec<_>>();
        let (mut x, mut y) = (x0,y0);
        for v in &values {
            if (x+v)%3==0 {
                (x,y) = ((y+2*v)%43, (x+y+5)%47);
            } else {
                (x,y) = ((2*x+v)%43, (x+2*y+v)%47);
            }
        }

        let cap = 20 + numbers.pick(7);
        let goods = (0..12).map(|_| [2 + numbers.pick(9), 3 + numbers.pick(20)]).collect::<Vec<_>>();
        let (mut best, mut weight) = (0,0);
        for selection in 1..(1<<goods.len()) {
            if selection & (selection << 1) != 0 {continue;}
            let (mut total,mut cost) = (0,0);
            for (index, pair) in goods.iter().enumerate() {
                if selection & (1<<index) != 0 { total += pair[1]; cost += pair[0]; }
            }
            if cost<=cap && (total>best || (total==best && cost<weight)) {
                (best,weight) = (total,cost);
            }
        }

        let grid = (0..6).map(|_| (0..6).map(|_| 1 + numbers.pick(5)).collect::<Vec<_>>()).collect::<Vec<_>>();
        // 状态保留到达该格的最后方向，改变方向时额外加 2；第一步没有转向。
        let mut paths = [[[(10000i64,0i64);2];6];6];
        paths[0][0] = [(grid[0][0],1);2];
        for row in 0..6 {
            for col in 0..6 {
                for dir in 0..2 {
                    if (dir==0 && col==0)||(dir==1 && row==0){continue;}
                    let prior=if dir==0 {paths[row][col-1]} else {paths[row-1][col]};
                    let plain=prior[dir];
                    let turn=prior[1-dir];
                    let best=plain.0.min(turn.0+2);
                    let count=if best==plain.0 {plain.1}else{0}
                        + if best==turn.0+2 {turn.1}else{0};
                    paths[row][col][dir]=(best+grid[row][col],count);
                }
            }
        }
        let end=paths[5][5];
        let shortest=end[0].0.min(end[1].0);
        let total_paths:i64=end.iter().filter(|p|p.0==shortest).map(|p|p.1).sum();
        let offers = (0..17).map(|_| [1 + numbers.pick(4),numbers.pick(23)-9]).collect::<Vec<_>>();
        let mut summary=[0i64;4];
        for [k,v] in &offers {
            let score=&mut summary[(k-1) as usize];
            *score=(*score+v).clamp(0,35);
        }
        let max=*summary.iter().max().unwrap_or(&0);
        let team=1+summary.iter().position(|n|*n==max).unwrap_or_default() as i64;
        let text=format!("独立计算四小题。按题序只输出一个包含 8 个整数的 JSON 数组，不附步骤或额外文字。每题依次贡献两个数。\n\
1. 初始 x={x0}, y={y0}。依次处理 v ∈ {values:?}，每一步都用旧值同时更新两数。若 x+v 能被 3 整除，则令 (x,y)=((y+2v) mod 43,(x+y+5) mod 47)，否则令 (x,y)=((2x+v) mod 43,(x+2y+v) mod 47)。求最终 x、y。\n\
2. 一批物品按 [重量,价值] 给出：{goods:?}。每件最多选一次，列表中位置相邻的两个物品不能同时选。重量总和不超过 {cap}。求最大总价值、达到该价值的最小总重量。\n\
3. 方格按行给出：{grid:?}。从左上走到右下，每步只能右移或下移一格，代价是路径上所有格子值之和（含起点和终点），再加上每次改变前进方向的额外 2 点。第一步不算转向。求最小代价、达到该代价的路径数。\n\
4. 每项为 [组号,分数]：{offers:?}。组号 1 至 4，各组初始总分是 0，按给出顺序逐项累加，每次相加后立刻将该组总分限制在 0 到 35 之间，即负数按 0 计，超过 35 按 35 计。求总分最高的组号、该组总分；平手选最小组号。");
        Self{text,answers:[x,y,best,weight,shortest,total_paths,team,max]}
    }

    pub fn score(&self, text:&str) -> Option<Value> {
        if text.len()>512 {return None;}
        let raw=text.trim();
        let raw=raw.strip_prefix("~~~json").and_then(|t|t.strip_suffix("~~~")).unwrap_or(raw);
        let raw=raw.strip_prefix("\x60\x60\x60json").and_then(|t|t.strip_suffix("\x60\x60\x60")).unwrap_or(raw);
        let user=serde_json::from_str::<[i64;8]>(raw.trim()).ok()?;
        let correct:Vec<_>=user.iter().zip(&self.answers).map(|(a,b)|a==b).collect();
        let pairs=correct.chunks_exact(2).map(|x|u32::from(x[0])+u32::from(x[1])).collect::<Vec<_>>();
        let hit=correct.iter().filter(|&&c|c).count();
        Some(json!({"correct":hit,"max":8,"blocks":pairs,"passed":pairs.iter().filter(|&&x|x==2).count(),"score":(hit as f64)*12.5}))
    }

    pub fn offline(&self) -> Value {
        json!({"questions":self.text,"answers":self.answers,"revision":REVISION})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reproducible() {
        for seed in 0..128 {
            let a=Exercise::new(seed);
            assert_eq!(a.answers,Exercise::new(seed).answers);
            assert_ne!(a.text,Exercise::new(seed+1).text);
            assert_eq!(a.score(&json!(a.answers).to_string()).unwrap()["correct"],8);
            assert!(a.score("[]").is_none());
            assert!(a.score("无有效回答").is_none());
        }
    }
}
