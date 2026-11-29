use diesel::PgConnection;

use crate::{
    error::app_error::AppError,
    models::{
        course::Course, course_assignment::NewCourseAssignment,
        course_curriculum::CourseCurriculum, curriculum::Curriculum, enums::QuotaType,
        major::Major, master_course::MasterCourse, professor::Professor, semester::Semester,
        user::User,
    },
    repository::{
        course_assignment_repository::CourseAssignmentRepository,
        course_curriculum_repository::CourseCurriculumRepository,
        course_pool_repository::CoursePoolRepository,
        course_preference_repository::CoursePreferenceRepository,
        professor_quota_repository::ProfessorQuotaRepository,
    },
};

/// Initializes a cost matrix of professor-course assignment priorities for the Hungarian algorithm.
///
/// Rows represent professors and columns represent courses.
/// If a professor has a preference for a course, its priority is used as the cost (lower is better).
/// Otherwise, the cost is `8` if the professor is in the course's master-course pool, or `9` if not.
/// Returns `AppError::DatabaseError` if a database lookup fails.
pub fn init_hungarian_matrix(
    conn: &mut PgConnection,
    courses: &Vec<(
        Course,
        CourseCurriculum,
        MasterCourse,
        Curriculum,
        Semester,
        Major,
    )>,
    professors: &Vec<(Professor, User, Semester)>,
) -> Result<Vec<Vec<i32>>, AppError> {
    let mut hungarian_matrix = vec![vec![0; courses.len()]; professors.len()];
    for (row_idx, (professor, _, _)) in professors.iter().enumerate() {
        for (col_idx, (course, _, _, _, _, _)) in courses.iter().enumerate() {
            hungarian_matrix[row_idx][col_idx] =
                match CoursePreferenceRepository::find_by_professor_id_and_course_id(
                    conn,
                    professor.id,
                    course.id,
                )
                .map_err(|_| AppError::DatabaseError)?
                .into_iter()
                .next()
                {
                    Some((course_preference, _, _, _, _, _, _, _, _)) => course_preference.priority,
                    None => {
                        let master_course_id = CourseCurriculumRepository::find_by_id(
                            conn,
                            course.course_curriculum_id,
                        )
                        .map_err(|_| AppError::DatabaseError)?
                        .1
                        .id;

                        if CoursePoolRepository::find_by_professor_id_and_master_course_id(
                            conn,
                            professor.id,
                            master_course_id,
                        )
                        .map_err(|_| AppError::DatabaseError)?
                        .is_empty()
                        {
                            9
                        } else {
                            8
                        }
                    }
                };
        }
    }

    Ok(hungarian_matrix)
}

/// Returns the minimum-cost one-to-one matching for a rectangular professor-course matrix.
///
/// The Hungarian implementation requires no more rows than columns. If there are more
/// professors than courses, the matrix is viewed transposed so every course is matched once
/// and each professor is still matched at most once.
fn hungarian_assignment(cost_matrix: &[Vec<i32>]) -> Vec<(usize, usize)> {
    let row_count = cost_matrix.len();
    if row_count == 0 {
        return Vec::new();
    }

    let column_count = cost_matrix[0].len();
    if column_count == 0 || cost_matrix.iter().any(|row| row.len() != column_count) {
        return Vec::new();
    }

    let transposed = row_count > column_count;
    let (assignment_rows, assignment_columns) = if transposed {
        (column_count, row_count)
    } else {
        (row_count, column_count)
    };
    let cost = |row: usize, column: usize| -> i64 {
        if transposed {
            i64::from(cost_matrix[column][row])
        } else {
            i64::from(cost_matrix[row][column])
        }
    };

    // `row_to_column[row]` stores the selected column for a 1-based row index.
    let mut row_potential = vec![0_i64; assignment_rows + 1];
    let mut column_potential = vec![0_i64; assignment_columns + 1];
    let mut column_to_row = vec![0_usize; assignment_columns + 1];
    let mut previous_column = vec![0_usize; assignment_columns + 1];
    let infinity = i64::MAX / 4;

    for row in 1..=assignment_rows {
        column_to_row[0] = row;
        let mut current_column = 0;
        let mut min_reduced_cost = vec![infinity; assignment_columns + 1];
        let mut used = vec![false; assignment_columns + 1];

        loop {
            used[current_column] = true;
            let current_row = column_to_row[current_column];
            let mut delta = infinity;
            let mut next_column = 0;

            for column in 1..=assignment_columns {
                if used[column] {
                    continue;
                }

                let reduced_cost = cost(current_row - 1, column - 1)
                    - row_potential[current_row]
                    - column_potential[column];
                if reduced_cost < min_reduced_cost[column] {
                    min_reduced_cost[column] = reduced_cost;
                    previous_column[column] = current_column;
                }
                if min_reduced_cost[column] < delta {
                    delta = min_reduced_cost[column];
                    next_column = column;
                }
            }

            for column in 0..=assignment_columns {
                if used[column] {
                    row_potential[column_to_row[column]] += delta;
                    column_potential[column] -= delta;
                } else {
                    min_reduced_cost[column] -= delta;
                }
            }
            current_column = next_column;
            if column_to_row[current_column] == 0 {
                break;
            }
        }

        loop {
            let prior_column = previous_column[current_column];
            column_to_row[current_column] = column_to_row[prior_column];
            current_column = prior_column;
            if current_column == 0 {
                break;
            }
        }
    }

    let mut assignments = Vec::with_capacity(assignment_rows);
    for column in 1..=assignment_columns {
        let row = column_to_row[column];
        if row == 0 {
            continue;
        }
        let pair = if transposed {
            (column - 1, row - 1)
        } else {
            (row - 1, column - 1)
        };
        assignments.push(pair);
    }
    assignments.sort_unstable();
    assignments
}

fn get_remaining_professor_quota(
    conn: &mut PgConnection,
    professor_id: i64,
    semester_id: i64,
) -> Result<i32, AppError> {
    let professor_quota = ProfessorQuotaRepository::find_by_professor_id_and_semester_id(
        conn,
        professor_id,
        semester_id,
    )
    .map_err(|_| AppError::DatabaseError)?;

    let quota_type = professor_quota.0.quota_type;

    Ok((professor_quota.0.quota_value
        - CourseAssignmentRepository::find_by_professor_id_and_semester_id(
            conn,
            professor_id,
            semester_id,
        )
        .map_err(|_| AppError::DatabaseError)?
        .iter()
        .map(|(_, _, _, master_course, _, _, _, _, _)| match quota_type {
            QuotaType::Credit => master_course.credit,
            QuotaType::Hour => master_course.lecture + master_course.practice,
        })
        .sum::<i32>())
        * match quota_type {
            QuotaType::Credit => 1,
            QuotaType::Hour => 3,
        })
}

fn apply_hungarian_assignments(
    conn: &mut PgConnection,
    courses: &mut Vec<(
        Course,
        CourseCurriculum,
        MasterCourse,
        Curriculum,
        Semester,
        Major,
    )>,
    professors: &mut Vec<(Professor, User, Semester)>,
    hungarian_matrix: &mut Vec<Vec<i32>>,
    semester_id: i64,
    assignments: &[(usize, usize)],
) -> Result<(), AppError> {
    let mut exhausted_professor_rows = Vec::new();

    // Persist the complete one-to-one matching before mutating any matrix indices.
    for &(professor_row, course_column) in assignments {
        CourseAssignmentRepository::create(
            conn,
            &NewCourseAssignment {
                course_id: courses[course_column].0.id,
                professor_id: professors[professor_row].0.id,
            },
        )
        .map_err(|_| AppError::DatabaseError)?;

        if get_remaining_professor_quota(conn, professors[professor_row].0.id, semester_id)? <= 0 {
            exhausted_professor_rows.push(professor_row);
        }
    }

    // Remove assigned courses and exhausted professors in descending order so the
    // remaining indices continue to refer to the same rows and columns.
    let mut assigned_course_columns: Vec<_> =
        assignments.iter().map(|&(_, column)| column).collect();
    assigned_course_columns.sort_unstable_by(|left, right| right.cmp(left));
    for column in assigned_course_columns {
        courses.remove(column);
        for row in hungarian_matrix.iter_mut() {
            row.remove(column);
        }
    }

    exhausted_professor_rows.sort_unstable_by(|left, right| right.cmp(left));
    exhausted_professor_rows.dedup();
    for row in exhausted_professor_rows {
        professors.remove(row);
        hungarian_matrix.remove(row);
    }

    Ok(())
}

pub fn execute_round(
    conn: &mut PgConnection,
    courses: &mut Vec<(
        Course,
        CourseCurriculum,
        MasterCourse,
        Curriculum,
        Semester,
        Major,
    )>,
    professors: &mut Vec<(Professor, User, Semester)>,
    hungarian_matrix: &mut Vec<Vec<i32>>,
    semester_id: i64,
) -> Result<(), AppError> {
    if courses.is_empty() || professors.is_empty() {
        return Ok(());
    }

    let assignments = hungarian_assignment(hungarian_matrix);
    apply_hungarian_assignments(
        conn,
        courses,
        professors,
        hungarian_matrix,
        semester_id,
        &assignments,
    )
}

pub fn execute_until_exhausted(
    conn: &mut PgConnection,
    courses: &mut Vec<(
        Course,
        CourseCurriculum,
        MasterCourse,
        Curriculum,
        Semester,
        Major,
    )>,
    professors: &mut Vec<(Professor, User, Semester)>,
    hungarian_matrix: &mut Vec<Vec<i32>>,
    semester_id: i64,
) -> Result<(), AppError> {
    while !courses.is_empty() && !professors.is_empty() {
        let courses_before = courses.len();
        let professors_before = professors.len();

        execute_round(conn, courses, professors, hungarian_matrix, semester_id)?;

        if courses.len() == courses_before && professors.len() == professors_before {
            break;
        }
    }

    Ok(())
}
