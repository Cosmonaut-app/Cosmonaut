//! Integration tests for query statistics and performance tracking

#[cfg(test)]
mod integration_tests {
    use crate::models::{ImportResult, QueryRequest, QueryResult, QueryStats, SavedQuery};
    use serde_json::json;

    /// Test realistic query scenarios with various result sizes
    #[test]
    fn test_query_statistics_small_dataset() {
        let documents = vec![
            json!({"id": "1", "name": "Alice", "age": 30}),
            json!({"id": "2", "name": "Bob", "age": 25}),
        ];

        let duration_ms = 45_u128;
        let request_charge = 2.83;
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        // Verify statistics make sense
        assert_eq!(result.count, 2);
        assert!(result.request_charge > 0.0);
        assert!(result.request_charge < 10.0); // Small query should be cheap
        assert!(result.duration_ms < 100); // Fast query
        assert!(result.ru_per_sec > 0.0);
    }

    #[test]
    fn test_query_statistics_medium_dataset() {
        let documents: Vec<serde_json::Value> = (0..50)
            .map(|i| {
                json!({
                    "id": format!("doc-{}", i),
                    "value": i * 10,
                    "category": format!("cat-{}", i % 5)
                })
            })
            .collect();

        let duration_ms = 180_u128;
        let request_charge = 8.45;
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 50);
        assert!(result.request_charge > 5.0);
        assert!(result.request_charge < 20.0);
        assert!(result.ru_per_sec > 40.0); // 8.45 / 0.18 ≈ 46.94 RU/s
    }

    #[test]
    fn test_query_statistics_large_dataset_with_limit() {
        // Simulate hitting max_items limit
        let documents: Vec<serde_json::Value> =
            (0..100).map(|i| json!({"id": i.to_string()})).collect();

        let duration_ms = 650_u128;
        let request_charge = 23.67;
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 100);
        assert!(result.request_charge > 20.0);
        assert!((result.ru_per_sec - 36.41).abs() < 0.1);
    }

    #[test]
    fn test_query_statistics_cross_partition_query() {
        // Cross-partition queries typically have higher RU costs
        let documents = vec![json!({"id": "1", "name": "Single Result"})];

        let duration_ms = 1250_u128;
        let request_charge = 89.34; // High RU for cross-partition
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 1);
        assert!(result.request_charge > 50.0); // Cross-partition is expensive
        assert!(result.duration_ms > 1000); // Typically slower
        assert!((result.ru_per_sec - 71.47).abs() < 0.1);
    }

    #[test]
    fn test_query_statistics_empty_results_still_cost_ru() {
        // Even queries that return no results consume RUs
        let result = QueryResult {
            documents: vec![],
            count: 0,
            request_charge: 2.83,
            duration_ms: 35,
            ru_per_sec: 80.86,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 0);
        assert!(result.documents.is_empty());
        assert!(result.request_charge > 2.0); // Minimum RU cost
    }

    #[test]
    fn test_query_statistics_aggregate_operations() {
        // Aggregate queries (COUNT, SUM, etc.) typically return few results
        // but may scan many documents
        let documents = vec![json!({"count": 1500})];

        let duration_ms = 425_u128;
        let request_charge = 15.89; // Higher RU due to scanning
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 1);
        assert!(result.request_charge > 10.0);
        assert!((result.ru_per_sec - 37.39).abs() < 0.1);
    }

    #[test]
    fn test_query_request_validation() {
        let valid_requests = vec![
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "db1".to_string(),
                container: "c1".to_string(),
                query: "SELECT * FROM c".to_string(),
                partition_key_value: Some("pk1".to_string()),
                max_items: Some(100),
            },
            QueryRequest {
                connection_id: "conn-2".to_string(),
                database: "db2".to_string(),
                container: "c2".to_string(),
                query: "SELECT c.id FROM c WHERE c.active = true".to_string(),
                partition_key_value: None,
                max_items: None,
            },
        ];

        for request in valid_requests {
            assert!(!request.connection_id.is_empty());
            assert!(!request.database.is_empty());
            assert!(!request.container.is_empty());
            assert!(!request.query.is_empty());
        }
    }

    #[test]
    fn test_ru_per_sec_calculation_precision() {
        let test_cases = vec![
            (10.0, 1000, 10.0),  // 10 RU in 1 second = 10 RU/s
            (5.0, 500, 10.0),    // 5 RU in 0.5 seconds = 10 RU/s
            (1.0, 100, 10.0),    // 1 RU in 0.1 seconds = 10 RU/s
            (2.5, 250, 10.0),    // 2.5 RU in 0.25 seconds = 10 RU/s
            (100.0, 5000, 20.0), // 100 RU in 5 seconds = 20 RU/s
            (3.25, 325, 10.0),   // 3.25 RU in 0.325 seconds = 10 RU/s
        ];

        for (charge, duration_ms, expected_ru_per_sec) in test_cases {
            let calculated = charge / (duration_ms as f64 / 1000.0);
            assert!(
                (calculated - expected_ru_per_sec).abs() < 0.01,
                "Failed for charge={}, duration={}: expected {}, got {}",
                charge,
                duration_ms,
                expected_ru_per_sec,
                calculated
            );
        }
    }

    #[test]
    fn test_query_result_edge_cases() {
        // Very fast query
        let fast_query = QueryResult {
            documents: vec![json!({"id": "1"})],
            count: 1,
            request_charge: 2.83,
            duration_ms: 5,
            ru_per_sec: 566.0,

            query_stats: QueryStats::default(),
        };
        assert!(fast_query.ru_per_sec > 500.0);

        // Very slow query
        let slow_query = QueryResult {
            documents: vec![json!({"id": "1"})],
            count: 1,
            request_charge: 5.0,
            duration_ms: 10000,
            ru_per_sec: 0.5,

            query_stats: QueryStats::default(),
        };
        assert!(slow_query.ru_per_sec < 1.0);

        // Very expensive query
        let expensive_query = QueryResult {
            documents: vec![],
            count: 0,
            request_charge: 500.0,
            duration_ms: 2000,
            ru_per_sec: 250.0,

            query_stats: QueryStats::default(),
        };
        assert!(expensive_query.request_charge > 400.0);
    }

    #[test]
    fn test_multiple_page_accumulation() {
        // Simulate a query that returns results across multiple pages
        // Each page has its own RU cost
        let page1_ru = 3.45;
        let page2_ru = 3.67;
        let page3_ru = 3.23;
        let total_ru = page1_ru + page2_ru + page3_ru;

        let all_documents: Vec<serde_json::Value> =
            (0..75).map(|i| json!({"id": i.to_string()})).collect();

        let duration_ms = 320_u128;
        let ru_per_sec = total_ru / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: all_documents.clone(),
            count: all_documents.len(),
            request_charge: total_ru,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 75);
        assert!((result.request_charge - 10.35).abs() < 0.01);
        assert!((result.ru_per_sec - 32.34).abs() < 0.1);
    }

    #[test]
    fn test_query_with_filters_and_projections() {
        // Complex queries with WHERE clauses and SELECT projections
        let documents = vec![
            json!({"id": "1", "name": "Alice", "salary": 75000}),
            json!({"id": "2", "name": "Bob", "salary": 82000}),
            json!({"id": "3", "name": "Charlie", "salary": 91000}),
        ];

        let duration_ms = 95_u128;
        let request_charge = 4.12;
        let ru_per_sec = request_charge / (duration_ms as f64 / 1000.0);

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 3);
        assert!(result.request_charge < 10.0);
        assert!((result.ru_per_sec - 43.37).abs() < 0.1);
    }

    #[test]
    fn test_saved_query_scopes() {
        // Connection-wide query (no database/container)
        let connection_query = SavedQuery {
            id: "q1".to_string(),
            name: "All Users".to_string(),
            query: "SELECT * FROM c WHERE c.type = 'user'".to_string(),
            connection_id: "conn-1".to_string(),
            database: None,
            container: None,
            created_at: "2026-02-07T14:00:00Z".to_string(),
        };
        assert!(connection_query.database.is_none());
        assert!(connection_query.container.is_none());

        // Database-scoped query
        let database_query = SavedQuery {
            id: "q2".to_string(),
            name: "Database Query".to_string(),
            query: "SELECT * FROM c".to_string(),
            connection_id: "conn-1".to_string(),
            database: Some("mydb".to_string()),
            container: None,
            created_at: "2026-02-07T14:00:00Z".to_string(),
        };
        assert!(database_query.database.is_some());
        assert!(database_query.container.is_none());

        // Container-scoped query (most specific)
        let container_query = SavedQuery {
            id: "q3".to_string(),
            name: "Container Query".to_string(),
            query: "SELECT TOP 10 * FROM c ORDER BY c._ts DESC".to_string(),
            connection_id: "conn-1".to_string(),
            database: Some("mydb".to_string()),
            container: Some("users".to_string()),
            created_at: "2026-02-07T14:00:00Z".to_string(),
        };
        assert!(container_query.database.is_some());
        assert!(container_query.container.is_some());
    }

    #[test]
    fn test_import_result_scenarios() {
        // Complete success
        let success = ImportResult {
            imported_count: 1000,
            failed_count: 0,
            errors: vec![],
            request_charge: 2500.0,
            duration_ms: 30000,
            aborted: false,
            backup_path: None,
        };
        assert_eq!(success.imported_count + success.failed_count, 1000);

        // Partial failure
        let partial = ImportResult {
            imported_count: 950,
            failed_count: 50,
            errors: vec![
                "Document doc-1: Conflict".to_string(),
                "Document doc-2: Invalid partition key".to_string(),
            ],
            request_charge: 2400.0,
            duration_ms: 28000,
            aborted: false,
            backup_path: None,
        };
        assert_eq!(partial.imported_count + partial.failed_count, 1000);
        assert!(partial.errors.len() <= partial.failed_count);

        // Complete failure
        let failure = ImportResult {
            imported_count: 0,
            failed_count: 100,
            errors: vec!["Container not found".to_string()],
            request_charge: 0.0,
            duration_ms: 500,
            aborted: false,
            backup_path: None,
        };
        assert_eq!(failure.imported_count, 0);
    }

    #[test]
    fn test_query_request_with_complex_sql() {
        let requests = vec![
            QueryRequest {
                connection_id: "c1".to_string(),
                database: "db".to_string(),
                container: "coll".to_string(),
                query: "SELECT VALUE COUNT(1) FROM c WHERE c.status = 'active'".to_string(),
                partition_key_value: None,
                max_items: None,
            },
            QueryRequest {
                connection_id: "c1".to_string(),
                database: "db".to_string(),
                container: "coll".to_string(),
                query: r#"SELECT c.id, c.name, ARRAY_LENGTH(c.items) as itemCount 
                          FROM c 
                          WHERE c.type = 'order' 
                          AND c.createdAt > '2026-01-01'
                          ORDER BY c.createdAt DESC"#
                    .to_string(),
                partition_key_value: Some("customer-123".to_string()),
                max_items: Some(50),
            },
            QueryRequest {
                connection_id: "c1".to_string(),
                database: "db".to_string(),
                container: "coll".to_string(),
                query: "SELECT c.id FROM c JOIN t IN c.tags WHERE t.name = 'important'".to_string(),
                partition_key_value: None,
                max_items: Some(1000),
            },
        ];

        for request in requests {
            assert!(!request.query.is_empty());
            assert!(request.query.contains("SELECT") || request.query.contains("select"));
        }
    }

    // ==================== Create/Delete Resource Tests ====================

    #[test]
    fn test_create_database_request_from_json() {
        // Simulates the JSON payload that comes from the frontend
        let json_str = r#"{
            "connection_id": "conn-abc",
            "database": "new-test-db"
        }"#;

        let request: crate::models::CreateDatabaseRequest = serde_json::from_str(json_str).unwrap();
        assert_eq!(request.connection_id, "conn-abc");
        assert_eq!(request.database, "new-test-db");
    }

    #[test]
    fn test_create_container_request_from_json_no_throughput() {
        let json_str = r#"{
            "connection_id": "conn-1",
            "database": "mydb",
            "container": "new-coll",
            "partition_key_paths": ["/tenantId"]
        }"#;

        let request: crate::models::CreateContainerRequest =
            serde_json::from_str(json_str).unwrap();
        assert_eq!(request.container, "new-coll");
        assert_eq!(request.partition_key_paths, vec!["/tenantId"]);
        assert!(request.throughput.is_none());
    }

    #[test]
    fn test_create_container_request_from_json_manual_throughput() {
        let json_str = r#"{
            "connection_id": "conn-1",
            "database": "mydb",
            "container": "coll",
            "partition_key_paths": ["/pk"],
            "throughput": {"type": "manual", "rus": 800}
        }"#;

        let request: crate::models::CreateContainerRequest =
            serde_json::from_str(json_str).unwrap();
        match request.throughput {
            Some(crate::models::ThroughputConfig::Manual { rus }) => assert_eq!(rus, 800),
            _ => panic!("Expected Manual throughput"),
        }
    }

    #[test]
    fn test_create_container_request_from_json_autoscale_throughput() {
        let json_str = r#"{
            "connection_id": "conn-1",
            "database": "mydb",
            "container": "coll",
            "partition_key_paths": ["/pk"],
            "throughput": {"type": "autoscale", "max_rus": 5000}
        }"#;

        let request: crate::models::CreateContainerRequest =
            serde_json::from_str(json_str).unwrap();
        match request.throughput {
            Some(crate::models::ThroughputConfig::Autoscale { max_rus }) => {
                assert_eq!(max_rus, 5000)
            }
            _ => panic!("Expected Autoscale throughput"),
        }
    }

    #[test]
    fn test_create_container_request_from_json_composite_keys() {
        let json_str = r#"{
            "connection_id": "conn-1",
            "database": "mydb",
            "container": "multi-pk-coll",
            "partition_key_paths": ["/tenant", "/region", "/userId"]
        }"#;

        let request: crate::models::CreateContainerRequest =
            serde_json::from_str(json_str).unwrap();
        assert_eq!(request.partition_key_paths.len(), 3);
        assert_eq!(request.partition_key_paths[0], "/tenant");
        assert_eq!(request.partition_key_paths[1], "/region");
        assert_eq!(request.partition_key_paths[2], "/userId");
    }

    #[test]
    fn test_throughput_config_invalid_type_errors() {
        let json_str = r#"{"type": "invalid", "rus": 400}"#;
        let result: Result<crate::models::ThroughputConfig, _> = serde_json::from_str(json_str);
        assert!(
            result.is_err(),
            "Invalid throughput type should fail to deserialize"
        );
    }

    #[test]
    fn test_container_identifier_roundtrip_for_delete() {
        use crate::models::ContainerIdentifier;

        let ident = ContainerIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db-to-delete".to_string(),
            container: "coll-to-delete".to_string(),
        };

        let serialized = serde_json::to_string(&ident).unwrap();
        let deserialized: ContainerIdentifier = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.connection_id, ident.connection_id);
        assert_eq!(deserialized.database, ident.database);
        assert_eq!(deserialized.container, ident.container);
    }

    #[test]
    fn test_create_delete_resource_flow_data_models() {
        use crate::models::{
            ContainerIdentifier, ContainerInfo, CreateContainerRequest, CreateDatabaseRequest,
            DatabaseInfo, ThroughputConfig,
        };

        // 1. Create database request
        let create_db = CreateDatabaseRequest {
            connection_id: "conn-1".to_string(),
            database: "flow-test-db".to_string(),
            throughput: None,
        };
        assert_eq!(create_db.database, "flow-test-db");

        // 2. Expected result after database creation
        let db_info = DatabaseInfo {
            id: create_db.database.clone(),
        };
        assert_eq!(db_info.id, "flow-test-db");

        // 3. Create container request within the new database
        let create_container = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: db_info.id.clone(),
            container: "flow-test-coll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: Some(ThroughputConfig::Manual { rus: 400 }),
        };
        assert_eq!(create_container.database, "flow-test-db");

        // 4. Expected result after container creation
        let container_info = ContainerInfo {
            id: create_container.container.clone(),
            partition_key_paths: create_container.partition_key_paths.clone(),
            client_encryption_policy: None,
        };
        assert_eq!(container_info.id, "flow-test-coll");
        assert_eq!(container_info.partition_key_paths, vec!["/pk"]);

        // 5. Delete container identifier
        let delete_ident = ContainerIdentifier {
            connection_id: "conn-1".to_string(),
            database: db_info.id.clone(),
            container: container_info.id.clone(),
        };
        assert_eq!(delete_ident.database, "flow-test-db");
        assert_eq!(delete_ident.container, "flow-test-coll");
    }

    // ==================== Document CRUD Flow Tests ====================

    #[test]
    fn test_document_crud_lifecycle() {
        use crate::models::DocumentIdentifier;

        // Simulate the full lifecycle: create → read → update → delete
        let connection_id = "conn-1";
        let database = "testdb";
        let container = "users";
        let pk_path = "/tenantId";
        let pk_value = "tenant-abc";

        // 1. Create a new document (via save/upsert)
        let new_doc = json!({
            "id": "user-001",
            "tenantId": "tenant-abc",
            "name": "Alice",
            "email": "alice@example.com",
            "createdAt": "2026-02-07T10:00:00Z"
        });
        assert_eq!(new_doc["id"].as_str().unwrap(), "user-001");

        // 2. Server returns the document with system properties
        let created_doc = json!({
            "id": "user-001",
            "tenantId": "tenant-abc",
            "name": "Alice",
            "email": "alice@example.com",
            "createdAt": "2026-02-07T10:00:00Z",
            "_rid": "abc123",
            "_self": "dbs/testdb/colls/users/docs/user-001",
            "_etag": "\"00000001\"",
            "_ts": 1707300000
        });
        assert!(created_doc["_etag"].as_str().is_some());
        assert!(created_doc["_ts"].as_i64().is_some());

        // 3. Update the document
        let mut updated_doc = created_doc.clone();
        updated_doc["name"] = json!("Alice Updated");
        updated_doc["email"] = json!("alice.new@example.com");
        assert_eq!(updated_doc["id"], "user-001"); // id unchanged
        assert_eq!(updated_doc["tenantId"], "tenant-abc"); // pk unchanged

        // 4. Build delete identifier
        let delete_ident = DocumentIdentifier {
            connection_id: connection_id.to_string(),
            database: database.to_string(),
            container: container.to_string(),
            document_id: "user-001".to_string(),
            partition_key_value: pk_value.to_string(),
        };
        assert_eq!(delete_ident.document_id, "user-001");

        // 5. Extract pk from document matches the identifier
        let extracted_pk =
            crate::commands::extract_partition_key_value(&new_doc, pk_path.trim_start_matches('/'));
        assert_eq!(extracted_pk, pk_value);
    }

    #[test]
    fn test_document_update_vs_create_semantics() {
        // Update (replace) should fail if document doesn't exist
        // Create (upsert) should succeed whether document exists or not
        //
        // This test validates the data models; actual behavior tested via integration tests
        let doc = json!({
            "id": "doc-1",
            "pk": "partition-1",
            "data": "test"
        });

        // For update: we need document_id extracted from the document
        let doc_id = doc["id"].as_str().unwrap();
        assert_eq!(doc_id, "doc-1");

        // For create: we send the full document (upsert doesn't need separate id)
        assert!(doc.is_object());
        assert!(doc.get("id").is_some());
    }

    #[test]
    fn test_document_with_complex_partition_key() {
        // Cosmos DB supports nested partition keys like /metadata/region
        let doc = json!({
            "id": "order-1",
            "metadata": {
                "region": "us-west-2",
                "environment": "production"
            },
            "amount": 99.99
        });

        let pk = crate::commands::extract_partition_key_value(&doc, "metadata/region");
        assert_eq!(pk, "us-west-2");
    }

    #[test]
    fn test_document_operations_with_various_pk_types() {
        // String partition key
        let doc_str = json!({"id": "1", "pk": "string-value"});
        let pk = crate::commands::extract_partition_key_value(&doc_str, "pk");
        assert_eq!(pk, "string-value");

        // Numeric partition key
        let doc_num = json!({"id": "2", "pk": 42});
        let pk = crate::commands::extract_partition_key_value(&doc_num, "pk");
        assert_eq!(pk, "42");

        // Boolean partition key
        let doc_bool = json!({"id": "3", "pk": true});
        let pk = crate::commands::extract_partition_key_value(&doc_bool, "pk");
        assert_eq!(pk, "true");

        // Using id as partition key (common pattern)
        let doc_id_pk = json!({"id": "doc-123", "name": "test"});
        let pk = crate::commands::extract_partition_key_value(&doc_id_pk, "id");
        assert_eq!(pk, "doc-123");
    }

    #[test]
    fn test_document_save_and_result_update_flow() {
        // Full flow: edit document → save → update results list
        let initial_results = QueryResult {
            documents: vec![
                json!({"id": "1", "name": "Alice", "score": 85}),
                json!({"id": "2", "name": "Bob", "score": 72}),
                json!({"id": "3", "name": "Charlie", "score": 91}),
            ],
            count: 3,
            request_charge: 5.5,
            duration_ms: 120,
            ru_per_sec: 45.83,

            query_stats: QueryStats::default(),
        };

        // User selects document at index 1 ("Bob") and edits it
        let selected_index = 1;
        let _edited_doc = json!({"id": "2", "name": "Bob", "score": 95}); // score changed

        // After save, server returns updated doc with new _ts
        let server_response = json!({
            "id": "2", "name": "Bob", "score": 95,
            "_ts": 1707400000, "_etag": "\"version-2\""
        });

        // Update the results list
        let mut updated_documents = initial_results.documents.clone();
        updated_documents[selected_index] = server_response.clone();

        assert_eq!(updated_documents[1]["score"], 95);
        assert_eq!(updated_documents[1]["_ts"], 1707400000);
        assert_eq!(updated_documents.len(), 3); // count unchanged
    }

    #[test]
    fn test_document_delete_and_result_update_flow() {
        // Full flow: select document → delete → remove from results
        let initial_results = QueryResult {
            documents: vec![
                json!({"id": "1", "name": "Alice"}),
                json!({"id": "2", "name": "Bob"}),
                json!({"id": "3", "name": "Charlie"}),
            ],
            count: 3,
            request_charge: 5.5,
            duration_ms: 120,
            ru_per_sec: 45.83,

            query_stats: QueryStats::default(),
        };

        // User deletes "Bob" (id: "2")
        let deleted_id = "2";
        let remaining: Vec<serde_json::Value> = initial_results
            .documents
            .iter()
            .filter(|d| d["id"].as_str() != Some(deleted_id))
            .cloned()
            .collect();

        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0]["name"], "Alice");
        assert_eq!(remaining[1]["name"], "Charlie");

        // Updated result
        let updated_result = QueryResult {
            documents: remaining.clone(),
            count: remaining.len(),
            ..initial_results
        };
        assert_eq!(updated_result.count, 2);
    }

    #[test]
    fn test_document_with_large_payload() {
        // Cosmos DB supports documents up to 2MB
        let large_array: Vec<serde_json::Value> = (0..1000)
            .map(|i| json!({"index": i, "data": format!("item-{}", i)}))
            .collect();

        let doc = json!({
            "id": "large-doc",
            "pk": "test",
            "items": large_array,
            "description": "A".repeat(10000) // 10KB string
        });

        assert_eq!(doc["items"].as_array().unwrap().len(), 1000);
        assert_eq!(doc["description"].as_str().unwrap().len(), 10000);

        // Serialization should work
        let serialized = serde_json::to_string(&doc).unwrap();
        assert!(serialized.len() > 10000);

        let back: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        assert_eq!(back["id"], "large-doc");
    }

    #[test]
    fn test_document_identifier_for_various_operations() {
        use crate::models::DocumentIdentifier;

        // Same identifier can be used for get, update, and delete
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db1".to_string(),
            container: "coll1".to_string(),
            document_id: "doc-42".to_string(),
            partition_key_value: "pk-value".to_string(),
        };

        // Roundtrip serialization (simulates Tauri IPC)
        let json = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ident);

        // Can clone for multiple operations
        let for_get = ident.clone();
        let for_delete = ident.clone();
        assert_eq!(for_get.document_id, for_delete.document_id);
    }

    #[test]
    fn test_boundary_max_items_values() {
        // Minimum practical value
        let min_request = QueryRequest {
            connection_id: "c".to_string(),
            database: "d".to_string(),
            container: "col".to_string(),
            query: "SELECT TOP 1 * FROM c".to_string(),
            partition_key_value: None,
            max_items: Some(1),
        };
        assert_eq!(min_request.max_items, Some(1));

        // Maximum allowed value (10000)
        let max_request = QueryRequest {
            connection_id: "c".to_string(),
            database: "d".to_string(),
            container: "col".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: None,
            max_items: Some(10000),
        };
        assert_eq!(max_request.max_items, Some(10000));
    }

    // ==================== Document Update/Delete Command Tests ====================

    #[test]
    fn test_validate_document_id_for_update() {
        use crate::commands::validate_document_id;

        // Valid cases
        assert_eq!(
            validate_document_id(&json!({"id": "doc-1"})).unwrap(),
            "doc-1"
        );
        assert_eq!(validate_document_id(&json!({"id": "a"})).unwrap(), "a");
        assert_eq!(
            validate_document_id(&json!({"id": "550e8400-e29b-41d4-a716-446655440000"})).unwrap(),
            "550e8400-e29b-41d4-a716-446655440000"
        );

        // Invalid cases
        assert!(validate_document_id(&json!({"no_id": "missing"})).is_err());
        assert!(validate_document_id(&json!({"id": ""})).is_err());
        assert!(validate_document_id(&json!({"id": 42})).is_err());
        assert!(validate_document_id(&json!({"id": null})).is_err());
        assert!(validate_document_id(&json!({"id": true})).is_err());
        assert!(validate_document_id(&json!({})).is_err());
    }

    #[test]
    fn test_validate_document_id_error_messages() {
        use crate::commands::validate_document_id;

        let missing_err = validate_document_id(&json!({"name": "test"})).unwrap_err();
        assert!(missing_err.to_string().contains("must have an 'id' field"));

        let empty_err = validate_document_id(&json!({"id": ""})).unwrap_err();
        assert!(empty_err.to_string().contains("cannot be empty"));
    }

    #[test]
    fn test_update_document_data_flow() {
        use crate::commands::validate_document_id;
        use crate::models::DocumentIdentifier;

        // Simulates the full update flow: validate → extract pk → build identifier
        let doc = json!({
            "id": "order-123",
            "customerId": "cust-abc",
            "total": 199.99,
            "status": "shipped",
            "_etag": "\"v2\"",
            "_ts": 1707400000
        });

        // Step 1: Validate document ID
        let doc_id = validate_document_id(&doc).unwrap();
        assert_eq!(doc_id, "order-123");

        // Step 2: Extract partition key
        let pk = crate::commands::extract_partition_key_value(&doc, "customerId");
        assert_eq!(pk, "cust-abc");

        // Step 3: Build identifier for potential re-read after update
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "orders-db".to_string(),
            container: "orders".to_string(),
            document_id: doc_id,
            partition_key_value: pk,
        };
        assert_eq!(ident.document_id, "order-123");
        assert_eq!(ident.partition_key_value, "cust-abc");
    }

    #[test]
    fn test_delete_document_data_flow() {
        use crate::models::DocumentIdentifier;

        // Simulates the delete flow: select document from results → build identifier → delete
        let query_results = [
            json!({"id": "user-1", "tenantId": "t1", "name": "Alice"}),
            json!({"id": "user-2", "tenantId": "t1", "name": "Bob"}),
            json!({"id": "user-3", "tenantId": "t2", "name": "Charlie"}),
        ];

        // User selects "Bob" for deletion
        let selected = &query_results[1];
        let doc_id = selected["id"].as_str().unwrap();
        let pk_value = crate::commands::extract_partition_key_value(selected, "tenantId");

        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "users".to_string(),
            document_id: doc_id.to_string(),
            partition_key_value: pk_value,
        };

        assert_eq!(ident.document_id, "user-2");
        assert_eq!(ident.partition_key_value, "t1");

        // Simulate removing from results
        let remaining: Vec<&serde_json::Value> = query_results
            .iter()
            .filter(|d| d["id"].as_str() != Some("user-2"))
            .collect();
        assert_eq!(remaining.len(), 2);
        assert_eq!(remaining[0]["name"], "Alice");
        assert_eq!(remaining[1]["name"], "Charlie");
    }

    #[test]
    fn test_update_document_concurrent_edit_scenario() {
        // Simulates detecting concurrent edits via _etag
        let original = json!({
            "id": "doc-1",
            "pk": "p1",
            "data": "original",
            "_etag": "\"version-1\"",
            "_ts": 1707300000
        });

        // Client A edits
        let mut edit_a = original.clone();
        edit_a["data"] = json!("edited by A");

        // Client B edits (from same original)
        let mut edit_b = original.clone();
        edit_b["data"] = json!("edited by B");

        // Both have valid IDs for update
        assert!(crate::commands::validate_document_id(&edit_a).is_ok());
        assert!(crate::commands::validate_document_id(&edit_b).is_ok());

        // Both carry the same original _etag (server would reject the second write)
        assert_eq!(edit_a["_etag"], edit_b["_etag"]);
    }

    #[test]
    fn test_delete_after_update_uses_same_identifier() {
        use crate::models::DocumentIdentifier;

        // After updating a document, deleting it should use the same identifier
        let updated_doc = json!({
            "id": "doc-1",
            "pk": "partition-a",
            "data": "updated",
            "_etag": "\"version-2\"",
            "_ts": 1707400000
        });

        let doc_id = crate::commands::validate_document_id(&updated_doc).unwrap();
        let pk = crate::commands::extract_partition_key_value(&updated_doc, "pk");

        let ident = DocumentIdentifier {
            connection_id: "c".to_string(),
            database: "d".to_string(),
            container: "col".to_string(),
            document_id: doc_id.clone(),
            partition_key_value: pk.clone(),
        };

        // Verify roundtrip
        let json_str = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json_str).unwrap();
        assert_eq!(back.document_id, "doc-1");
        assert_eq!(back.partition_key_value, "partition-a");
    }

    #[test]
    fn test_query_result_with_nested_documents() {
        let documents = vec![json!({
            "id": "order-1",
            "customer": {
                "id": "cust-1",
                "name": "Alice",
                "address": {
                    "city": "Seattle",
                    "country": "USA"
                }
            },
            "items": [
                {"sku": "SKU-001", "qty": 2, "price": 29.99},
                {"sku": "SKU-002", "qty": 1, "price": 49.99}
            ],
            "metadata": {
                "tags": ["priority", "express"],
                "notes": null
            }
        })];

        let result = QueryResult {
            documents: documents.clone(),
            count: 1,
            request_charge: 3.5,
            duration_ms: 50,
            ru_per_sec: 70.0,

            query_stats: QueryStats::default(),
        };

        // Verify nested access works
        assert_eq!(
            result.documents[0]["customer"]["address"]["city"],
            "Seattle"
        );
        assert_eq!(result.documents[0]["items"][0]["sku"], "SKU-001");
        assert!(result.documents[0]["metadata"]["notes"].is_null());
    }
}
