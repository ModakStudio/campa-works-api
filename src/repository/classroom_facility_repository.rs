use std::collections::HashMap;

use diesel::prelude::*;

use crate::{
    dto::classroom_facility::ClassroomFacilityQueryResult,
    models::{
        classroom::Classroom,
        classroom_facility::{ClassroomFacility, NewClassroomFacility},
        facility::Facility,
    },
    schema::{classroom, classroom_facility, facility},
};

macro_rules! apply_classroom_facility_query_filters {
    ($query:expr, $params:expr) => {{
        let mut query = $query;

        if let Some(classroom_facility_id) = $params
            .get("classroom_facility_id")
            .and_then(|value| value.parse::<i64>().ok())
        {
            query = query.filter(classroom_facility::id.eq(classroom_facility_id));
        }

        query = $crate::apply_classroom_query_filters!(query, $params);

        query = $crate::apply_facility_query_filters!(query, $params);

        query
    }};
}

pub struct ClassroomFacilityRepository;

impl ClassroomFacilityRepository {
    pub fn create(
        conn: &mut PgConnection,
        new_classroom_facility: &NewClassroomFacility,
    ) -> QueryResult<ClassroomFacility> {
        diesel::insert_into(classroom_facility::table)
            .values(new_classroom_facility)
            .returning(ClassroomFacility::as_returning())
            .get_result(conn)
    }

    pub fn find_all(
        conn: &mut PgConnection,
        params: &HashMap<String, String>,
    ) -> QueryResult<Vec<ClassroomFacilityQueryResult>> {
        let mut query = classroom_facility::table
            .inner_join(classroom::table)
            .inner_join(facility::table)
            .into_boxed();

        query = apply_classroom_facility_query_filters!(query, params);

        query
            .select((
                ClassroomFacility::as_select(),
                Classroom::as_select(),
                Facility::as_select(),
            ))
            .load(conn)
    }

    pub fn find_by_id(
        conn: &mut PgConnection,
        classroom_facility_id: i64,
    ) -> QueryResult<ClassroomFacilityQueryResult> {
        classroom_facility::table
            .inner_join(classroom::table)
            .inner_join(facility::table)
            .filter(classroom_facility::id.eq(classroom_facility_id))
            .select((
                ClassroomFacility::as_select(),
                Classroom::as_select(),
                Facility::as_select(),
            ))
            .first(conn)
    }

    pub fn find_by_classroom_id_and_facility_id(
        conn: &mut PgConnection,
        target_classroom_id: i64,
        target_facility_id: i64,
    ) -> QueryResult<ClassroomFacilityQueryResult> {
        classroom_facility::table
            .inner_join(classroom::table)
            .inner_join(facility::table)
            .filter(classroom_facility::classroom_id.eq(target_classroom_id))
            .filter(classroom_facility::facility_id.eq(target_facility_id))
            .select((
                ClassroomFacility::as_select(),
                Classroom::as_select(),
                Facility::as_select(),
            ))
            .first(conn)
    }

    pub fn delete(conn: &mut PgConnection, classroom_facility_id: i64) -> QueryResult<usize> {
        diesel::delete(
            classroom_facility::table.filter(classroom_facility::id.eq(classroom_facility_id)),
        )
        .execute(conn)
    }
}
