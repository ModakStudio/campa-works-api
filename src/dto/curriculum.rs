use serde::{Deserialize, Serialize};

use crate::{
    dto::{major::MajorResponse, semester::SemesterResponse},
    models::{curriculum::Curriculum, major::Major, semester::Semester},
};

#[derive(Debug, Deserialize)]
pub struct CreateCurriculumRequest {
    pub semester_id: i64,
    pub major_id: i64,
    pub grade: i32,
}

#[derive(Debug, Serialize)]
pub struct CurriculumResponse {
    pub id: i64,

    pub semester: SemesterResponse,
    pub major: MajorResponse,
    pub grade: i32,
}

pub type CurriculumQueryResult = (Curriculum, Semester, Major);

impl From<CurriculumQueryResult> for CurriculumResponse {
    fn from((curriculum, semester, major): CurriculumQueryResult) -> Self {
        Self {
            id: curriculum.id,

            semester: SemesterResponse::from(semester),
            major: MajorResponse::from(major),
            grade: curriculum.grade,
        }
    }
}
