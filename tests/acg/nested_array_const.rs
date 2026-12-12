const ROWS: usize = 2;
const fn table<const WIDTH: usize, const HEIGHT: usize, const FACTOR: usize>() -> [[u32; WIDTH]; HEIGHT] {
    let mut grid = [[0u32; WIDTH]; HEIGHT];
    let mut row = 0;
    while row < HEIGHT {
        let mut column = 0;
        while column < WIDTH {
            grid[row][column] = (row + (column + 1) * FACTOR) as u32;
            if column > 0 {
                grid[row][column] += grid[row][column - 1];
            }
            column += 1;
        }
        row += 1;
    }
    grid
}
static TABLE: [[u32; 3]; ROWS] = table::<3, ROWS, 2>();

struct Offset<const FACTOR: usize>;

impl<const FACTOR: usize> Offset<FACTOR> {
    const TABLE: [[u32; 3]; ROWS] = table::<3, ROWS, FACTOR>();
}

static ASSOC: [[u32; 3]; ROWS] = Offset::<3>::TABLE;

const fn flags() -> [[bool; 2]; 2] {
    let mut grid = [[false; 2]; 2];
    grid[1] = [true, false];
    grid[0][1] = grid[1][0];
    grid
}

static FLAGS: [[bool; 2]; 2] = flags();
static INLINE: [[u16; 2]; 2] = {
    let mut grid = [[0u16; 2]; 2];
    grid[1] = [3, 4];
    grid[0][1] = grid[1][0];
    grid
};

fn main() {
    println!("{} {} {}", TABLE[0][0], TABLE[1][1], TABLE[1][2]);
    println!("{} {}", ASSOC[0][2], ASSOC[1][2]);
    println!("{} {} {}", FLAGS[0][1], FLAGS[1][1], INLINE[0][1]);
}
