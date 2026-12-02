use diesel::PgConnection;

use crate::{
    dto::course::CourseQueryResult,
    error::app_error::AppError,
    models::{
        course::Course,
        course_assignment::NewCourseAssignment,
        course_curriculum::CourseCurriculum,
        enums::{CourseCategory, CourseType, QuotaType},
        master_course::MasterCourse,
        professor::Professor,
        semester::Semester,
        user::User,
    },
    repository::{
        course_assignment_repository::CourseAssignmentRepository,
        course_preference_repository::CoursePreferenceRepository,
        professor_quota_repository::ProfessorQuotaRepository,
    },
};

/// Evaluates the cost of assigning a professor to a course for the Hungarian algorithm.
///
/// The cost is based on the professor's saved preference for the course,
/// whether they were previously assigned to the same master course,
/// and the course's type and category.
/// Returns `AppError::DatabaseError` if a database lookup fails.
fn eval_hungarian_value(
    conn: &mut PgConnection,
    professor: &Professor,
    course: &Course,
    course_curriculum: &CourseCurriculum,
    master_course: &MasterCourse,
) -> Result<i32, AppError> {
    let hungarian_value = match CoursePreferenceRepository::find_by_professor_id_and_course_id(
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
            if CourseAssignmentRepository::find_by_professor_id_and_master_course_id(
                conn,
                professor.id,
                master_course.id,
            )
            .map_err(|_| AppError::DatabaseError)?
            .is_empty()
            {
                match (master_course.course_type, course_curriculum.course_category) {
                    (CourseType::Undergraduate, CourseCategory::MajorRequired) => 8,
                    (CourseType::Undergraduate, CourseCategory::MajorElective) => 9,
                    (CourseType::Graduate, _) => 10,
                    (_, _) => 99,
                }
            } else {
                7
            }
        }
    };
    Ok(hungarian_value)
}

/// Builds the professor-by-course cost matrix used by the Hungarian algorithm.
///
/// Each row corresponds to an entry in `professors`, and each column corresponds to an entry in `courses`.
/// A saved preference's priority is used as its cost (lower costs are preferred).
/// Without a saved preference, the cost is `7` when the professor was previously assigned to the same master course,
/// `8` for an undergraduate major-required course, `9` for an undergraduate major-elective course,
/// `10` for a graduate course, and `99` for any other course.
/// Returns `AppError::DatabaseError` if a database lookup fails.
fn init_hungarian_matrix(
    conn: &mut PgConnection,
    courses: &[CourseQueryResult],
    professors: &[(Professor, User, Semester)],
) -> Result<Vec<Vec<i32>>, AppError> {
    let mut hungarian_matrix = vec![vec![0; courses.len()]; professors.len()];
    for (row_idx, (professor, _, _)) in professors.iter().enumerate() {
        for (col_idx, (course, course_curriculum, master_course, _, _, _)) in
            courses.iter().enumerate()
        {
            hungarian_matrix[row_idx][col_idx] =
                eval_hungarian_value(conn, professor, course, course_curriculum, master_course)?;
        }
    }

    Ok(hungarian_matrix)
}

/// Finds a minimum-cost one-to-one matching for a rectangular professor-course cost matrix.
///
/// Returns `(professor_row, course_column)` index pairs.
/// The matching contains `min(professor_count, course_count)` pairs, so each professor and course appears at most once.
/// The Hungarian implementation requires no more rows than columns; when there are more professors than courses,
/// the matrix is viewed as transposed and the returned indices are mapped back to the original orientation.
/// An empty or non-rectangular matrix produces no pairs.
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

/// Calculates a professor's remaining teaching quota for a semester after existing assignments.
///
/// Credit quotas are reduced by assigned credits; hour quotas are reduced by assigned lecture and practice hours.
/// The result is scaled consistently with the quota type and is used to decide
/// whether the professor can participate in another assignment round.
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

/// Persists one Hungarian matching and removes its courses and exhausted professors from the inputs.
///
/// Matching indices refer to the matrix and vectors as they were at the start of this call.
/// Courses and professors are removed only after all assignments are persisted,
/// in descending index order to keep the remaining matrix aligned with both vectors.
fn apply_hungarian_assignments(
    conn: &mut PgConnection,
    courses: &mut Vec<CourseQueryResult>,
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

/// Computes and applies one minimum-cost matching round for the remaining courses and professors.
///
/// Each professor can receive at most one course in this round.
/// Professors whose quota is exhausted by their assignment are removed,
/// while professors with quota remaining can participate in later rounds.
/// The cost matrix is updated in place as courses and exhausted professors are removed.
fn execute_round(
    conn: &mut PgConnection,
    courses: &mut Vec<CourseQueryResult>,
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

/// Repeats minimum-cost matching rounds until no courses or eligible professors remain.
///
/// A professor may receive courses in multiple rounds while quota remains.
/// Any courses left after all professors are exhausted remain unassigned;
/// this function currently returns `Ok(())` in that case.
/// Database failures encountered while saving assignments or reading quotas are returned as `AppError`.
pub fn run_auto(
    conn: &mut PgConnection,
    courses: &mut Vec<CourseQueryResult>,
    professors: &mut Vec<(Professor, User, Semester)>,
    semester_id: i64,
) -> Result<(), AppError> {
    // Initialize assignment costs (rows: professors, columns: courses; lower costs are preferred).
    let mut hungarian_matrix = init_hungarian_matrix(conn, courses, professors)?;

    while !courses.is_empty() && !professors.is_empty() {
        let courses_before = courses.len();
        let professors_before = professors.len();

        execute_round(
            conn,
            courses,
            professors,
            &mut hungarian_matrix,
            semester_id,
        )?;

        if courses.len() == courses_before && professors.len() == professors_before {
            break;
        }
    }

    Ok(())
}
