trait AppError {}

#[derive(Debug)]
struct InputError;
impl AppError for InputError {}

#[derive(Debug)]
struct Report;
impl<E: AppError> From<E> for Report {
    fn from(_: E) -> Self {
        Report
    }
}

struct Field {
    name: Option<u32>,
    valid: bool,
}

enum Fields {
    Named(Vec<Field>),
    Unnamed(Vec<Field>),
    Empty,
}

fn from_field(field: Field, number: u32) -> Result<Option<u32>, InputError> {
    if field.valid { Ok(Some(number)) } else { Err(InputError) }
}

fn count(source: Fields) -> Result<usize, Report> {
    let (_, fields) = match source {
        Fields::Named(fields) => (true, fields.into_iter().collect()),
        Fields::Unnamed(fields) => (false, fields.into_iter().collect()),
        Fields::Empty => (false, Vec::new()),
    };
    let mut number = 1;
    let fields = fields.into_iter().enumerate().flat_map(|(index, field)| {
        let key = field.name.unwrap_or(index as u32);
        match from_field(field, number) {
            Ok(Some(field)) => {
                number += 1;
                Some(Ok((key, field)))
            }
            Ok(None) => None,
            Err(error) => Some(Err(error)),
        }
    }).collect::<Result<Vec<_>, _>>()?;
    Ok(fields.len())
}

fn main() {
    println!("{:?}", count(Fields::Named(vec![Field { name: Some(7), valid: true }])));
    println!("{:?}", count(Fields::Unnamed(vec![Field { name: None, valid: false }])));
    println!("{:?}", count(Fields::Empty));
}
