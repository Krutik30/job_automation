//! Curated skill dictionary used by rules-based JD analysis and fit matching.
//! The user's own saved skills and project technologies are added at runtime.

use super::text::{contains_term, count_term};

pub struct SkillDef {
    pub name: &'static str,
    /// Lowercase aliases matched case-insensitively (the lowercase name is implied).
    pub aliases: &'static [&'static str],
    /// Aliases matched case-sensitively (for ambiguous words like "Go", "Swift").
    pub cs_aliases: &'static [&'static str],
    /// Family for transferable-skill detection ("" = none).
    pub family: &'static str,
    pub is_tech: bool,
}

macro_rules! sk {
    ($name:literal, [$($a:literal),*], [$($cs:literal),*], $family:literal) => {
        SkillDef { name: $name, aliases: &[$($a),*], cs_aliases: &[$($cs),*], family: $family, is_tech: true }
    };
    ($name:literal, [$($a:literal),*], $family:literal) => {
        SkillDef { name: $name, aliases: &[$($a),*], cs_aliases: &[], family: $family, is_tech: true }
    };
}

macro_rules! soft {
    ($name:literal, [$($a:literal),*]) => {
        SkillDef { name: $name, aliases: &[$($a),*], cs_aliases: &[], family: "practice", is_tech: false }
    };
}

pub static SKILLS: &[SkillDef] = &[
    // Languages
    sk!("JavaScript", ["javascript", "ecmascript", "es6"], ["JS"], "js_lang"),
    sk!("TypeScript", ["typescript"], ["TS"], "js_lang"),
    sk!("Python", ["python", "python3"], "scripting"),
    sk!("Java", ["java", "java 8", "java 11", "java 17", "j2ee", "jakarta ee"], "jvm"),
    sk!("Kotlin", ["kotlin"], "jvm"),
    sk!("Scala", ["scala"], "jvm"),
    sk!("C#", ["c#", "csharp", "c sharp"], "dotnet"),
    sk!(".NET", [".net", "dotnet", ".net core", "asp.net", "asp.net core"], "dotnet"),
    sk!("C++", ["c++", "cpp"], "systems"),
    sk!("Rust", ["rust", "rustlang"], "systems"),
    sk!("Go", ["golang", "go lang"], ["Go"], "systems"),
    sk!("Ruby", ["ruby"], "scripting"),
    sk!("PHP", ["php"], "scripting"),
    sk!("Swift", ["swiftui"], ["Swift"], "mobile"),
    sk!("Objective-C", ["objective-c", "objective c"], "mobile"),
    sk!("Dart", ["dart"], "mobile"),
    sk!("Elixir", ["elixir"], "functional"),
    sk!("Haskell", ["haskell"], "functional"),
    sk!("Clojure", ["clojure"], "functional"),
    sk!("Perl", ["perl"], "scripting"),
    sk!("Bash", ["bash", "shell scripting", "shell script"], "scripting"),
    sk!("PowerShell", ["powershell"], "scripting"),
    sk!("SQL", ["sql", "t-sql", "pl/sql", "plsql", "tsql"], "sql_lang"),
    sk!("R", ["r programming", "rstudio"], "data_lang"),
    sk!("MATLAB", ["matlab"], "data_lang"),
    sk!("Solidity", ["solidity"], ""),
    // Frontend
    sk!("React", ["react", "react.js", "reactjs"], "frontend_fw"),
    sk!("Next.js", ["next.js", "nextjs"], "frontend_meta"),
    sk!("Angular", ["angular", "angularjs", "angular.js"], "frontend_fw"),
    sk!("Vue.js", ["vue", "vue.js", "vuejs", "nuxt", "nuxt.js"], "frontend_fw"),
    sk!("Svelte", ["svelte", "sveltekit"], "frontend_fw"),
    sk!("Redux", ["redux", "redux toolkit"], "state_mgmt"),
    sk!("HTML", ["html", "html5"], "web_basics"),
    sk!("CSS", ["css", "css3", "sass", "scss"], "web_basics"),
    sk!("Tailwind CSS", ["tailwind", "tailwindcss", "tailwind css"], "web_basics"),
    sk!("Webpack", ["webpack"], "bundler"),
    sk!("Vite", ["vite", "vitejs"], "bundler"),
    sk!("jQuery", ["jquery"], "web_basics"),
    // Mobile
    sk!("React Native", ["react native", "react-native"], "mobile_xplat"),
    sk!("Flutter", ["flutter"], "mobile_xplat"),
    sk!("Android", ["android", "android sdk"], "mobile"),
    sk!("iOS", ["ios", "ios development"], "mobile"),
    // Backend frameworks
    sk!("Node.js", ["node.js", "nodejs", "node js"], ["Node"], "backend_js"),
    sk!("Express", ["express.js", "expressjs"], ["Express"], "backend_js"),
    sk!("NestJS", ["nestjs", "nest.js"], "backend_js"),
    sk!("Django", ["django", "django rest framework"], "py_web"),
    sk!("Flask", ["flask"], "py_web"),
    sk!("FastAPI", ["fastapi"], "py_web"),
    sk!("Spring Boot", ["spring boot", "spring framework", "springboot", "spring mvc"], "jvm_web"),
    sk!("Ruby on Rails", ["ruby on rails", "rails"], [], "ruby_web"),
    sk!("Laravel", ["laravel"], "php_web"),
    sk!("Axum", ["axum", "actix", "actix-web", "tokio"], "rust_web"),
    sk!("GraphQL", ["graphql", "apollo"], "api"),
    sk!("REST APIs", ["restful", "rest api", "rest apis", "restful apis", "rest services", "openapi", "swagger"], ["REST"], "api"),
    sk!("gRPC", ["grpc", "protobuf", "protocol buffers"], "api"),
    sk!("Microservices", ["microservices", "microservice", "micro-services", "service-oriented architecture", "soa"], "architecture"),
    sk!("Event-driven architecture", ["event-driven", "event driven", "event sourcing", "cqrs"], "architecture"),
    sk!("Distributed systems", ["distributed systems", "distributed system"], "architecture"),
    sk!("System design", ["system design", "software architecture", "solution architecture"], "architecture"),
    // Databases
    sk!("PostgreSQL", ["postgresql", "postgres", "psql"], "sql_db"),
    sk!("MySQL", ["mysql", "mariadb"], "sql_db"),
    sk!("SQL Server", ["sql server", "mssql", "ms sql"], "sql_db"),
    sk!("Oracle Database", ["oracle db", "oracle database", "oracle"], "sql_db"),
    sk!("SQLite", ["sqlite"], "sql_db"),
    sk!("MongoDB", ["mongodb", "mongo"], "nosql"),
    sk!("DynamoDB", ["dynamodb"], "nosql"),
    sk!("Cassandra", ["cassandra", "scylladb"], "nosql"),
    sk!("Redis", ["redis", "memcached"], "cache"),
    sk!("Elasticsearch", ["elasticsearch", "elastic search", "opensearch", "elk", "solr"], "search"),
    sk!("Snowflake", ["snowflake"], "warehouse"),
    sk!("BigQuery", ["bigquery", "big query"], "warehouse"),
    sk!("Redshift", ["redshift"], "warehouse"),
    sk!("Databricks", ["databricks"], "warehouse"),
    // Cloud / DevOps
    sk!("AWS", ["aws", "amazon web services", "ec2", "s3", "lambda", "aws lambda"], "cloud"),
    sk!("Azure", ["azure", "microsoft azure"], "cloud"),
    sk!("GCP", ["gcp", "google cloud", "google cloud platform"], "cloud"),
    sk!("Docker", ["docker", "containers", "containerization", "podman"], "containers"),
    sk!("Kubernetes", ["kubernetes", "k8s", "eks", "aks", "gke", "openshift", "helm"], "orchestration"),
    sk!("Terraform", ["terraform", "infrastructure as code", "iac", "pulumi", "cloudformation"], "iac"),
    sk!("Ansible", ["ansible", "chef", "puppet"], "config_mgmt"),
    sk!("CI/CD", ["ci/cd", "ci / cd", "continuous integration", "continuous delivery", "continuous deployment"], "ci"),
    sk!("Jenkins", ["jenkins"], "ci"),
    sk!("GitHub Actions", ["github actions"], "ci"),
    sk!("GitLab CI", ["gitlab ci", "gitlab-ci", "gitlab"], "ci"),
    sk!("Git", ["git", "github", "bitbucket", "version control"], "vcs"),
    sk!("Linux", ["linux", "unix", "ubuntu", "rhel"], "os"),
    sk!("Nginx", ["nginx", "apache httpd", "haproxy"], "web_server"),
    sk!("Prometheus", ["prometheus", "grafana"], "observability"),
    sk!("Datadog", ["datadog", "new relic", "splunk", "dynatrace"], "observability"),
    sk!("Observability", ["observability", "monitoring", "opentelemetry", "tracing"], "observability"),
    sk!("SRE", ["site reliability", "sre", "on-call", "incident management"], "reliability"),
    // Messaging / data
    sk!("Kafka", ["kafka", "apache kafka", "kinesis"], "messaging"),
    sk!("RabbitMQ", ["rabbitmq", "activemq", "sqs", "pub/sub", "pubsub", "nats"], "messaging"),
    sk!("Apache Spark", ["apache spark", "pyspark", "spark sql"], ["Spark"], "big_data"),
    sk!("Hadoop", ["hadoop", "hive", "hdfs"], "big_data"),
    sk!("Airflow", ["airflow", "apache airflow", "dagster", "prefect"], "orchestration_data"),
    sk!("dbt", ["dbt"], "data_modeling"),
    sk!("ETL", ["etl", "elt", "data pipelines", "data pipeline"], "data_eng"),
    sk!("Data modeling", ["data modeling", "data modelling", "dimensional modeling"], "data_modeling"),
    sk!("Tableau", ["tableau"], "bi"),
    sk!("Power BI", ["power bi", "powerbi"], "bi"),
    sk!("Looker", ["looker"], "bi"),
    sk!("Excel", ["microsoft excel", "advanced excel", "vba"], ["Excel"], "bi"),
    sk!("Pandas", ["pandas", "numpy"], "data_lib"),
    // ML / AI
    sk!("Machine learning", ["machine learning", "ml models", "ml engineering"], ["ML"], "ml"),
    sk!("Deep learning", ["deep learning", "neural networks", "neural network"], "ml"),
    sk!("TensorFlow", ["tensorflow", "keras"], "ml_fw"),
    sk!("PyTorch", ["pytorch", "torch"], "ml_fw"),
    sk!("scikit-learn", ["scikit-learn", "sklearn"], "ml_fw"),
    sk!("NLP", ["nlp", "natural language processing"], "ml"),
    sk!("Computer vision", ["computer vision", "opencv"], "ml"),
    sk!("LLMs", ["llm", "llms", "large language models", "generative ai", "genai", "prompt engineering", "rag", "langchain"], "ml"),
    sk!("MLOps", ["mlops", "mlflow", "kubeflow", "sagemaker"], "ml"),
    sk!("Statistics", ["statistics", "statistical analysis", "a/b testing", "experimentation"], "data_analysis"),
    // Testing / quality
    sk!("Unit testing", ["unit testing", "unit tests", "tdd", "test-driven"], "testing"),
    sk!("Jest", ["jest", "vitest", "mocha"], "testing"),
    sk!("Cypress", ["cypress", "playwright", "selenium", "e2e testing", "end-to-end testing"], "testing"),
    sk!("JUnit", ["junit", "pytest", "testng"], "testing"),
    sk!("Performance optimization", ["performance optimization", "performance tuning", "profiling", "load testing"], "performance"),
    // Security
    sk!("Application security", ["application security", "appsec", "owasp", "secure coding"], "security"),
    sk!("OAuth", ["oauth", "oauth2", "openid connect", "oidc", "saml", "sso", "jwt"], "security"),
    sk!("HIPAA", ["hipaa", "hl7", "fhir"], "compliance"),
    sk!("SOC 2", ["soc 2", "soc2", "iso 27001", "pci", "pci dss", "gdpr"], "compliance"),
    // Tools / platforms
    sk!("Jira", ["jira", "confluence"], "tools"),
    sk!("Figma", ["figma", "sketch", "adobe xd"], "design"),
    sk!("Salesforce", ["salesforce", "apex"], "crm"),
    sk!("SAP", ["sap", "sap hana", "abap"], "erp"),
    sk!("WebSockets", ["websockets", "websocket", "socket.io"], "realtime"),
    sk!("Unity", ["unity3d"], ["Unity"], "gamedev"),
    // Practices / soft skills
    soft!("Agile", ["agile", "scrum", "kanban", "sprint planning"]),
    soft!("Leadership", ["leadership", "technical leadership", "lead a team", "leading teams", "people management"]),
    soft!("Mentoring", ["mentoring", "mentor", "coaching"]),
    soft!("Communication", ["communication skills", "written communication", "verbal communication", "excellent communication"]),
    soft!("Stakeholder management", ["stakeholder management", "stakeholders", "cross-functional"]),
    soft!("Project management", ["project management", "program management", "pmp"]),
    soft!("Product management", ["product management", "product roadmap", "roadmapping"]),
    soft!("Problem solving", ["problem solving", "problem-solving", "analytical skills"]),
    soft!("Code review", ["code review", "code reviews"]),
];

pub fn find_def(name: &str) -> Option<&'static SkillDef> {
    let lower = name.trim().to_lowercase();
    SKILLS.iter().find(|def| {
        def.name.to_lowercase() == lower || def.aliases.iter().any(|a| *a == lower)
    })
}

/// Canonical display name for a skill string.
pub fn canonical(name: &str) -> String {
    find_def(name).map(|d| d.name.to_string()).unwrap_or_else(|| name.trim().to_string())
}

pub fn family_of(name: &str) -> Option<&'static str> {
    find_def(name).map(|d| d.family).filter(|f| !f.is_empty() && *f != "practice")
}

/// All lowercase aliases for a skill name (including the name itself).
pub fn aliases_for(name: &str) -> Vec<String> {
    let mut out = vec![name.trim().to_lowercase()];
    if let Some(def) = find_def(name) {
        out.push(def.name.to_lowercase());
        out.extend(def.aliases.iter().map(|a| a.to_string()));
    }
    out.sort();
    out.dedup();
    out.retain(|a| !a.is_empty());
    out
}

pub fn case_sensitive_aliases_for(name: &str) -> Vec<&'static str> {
    find_def(name).map(|d| d.cs_aliases.to_vec()).unwrap_or_default()
}

/// Does `text` mention the skill? `lower` must be `text.to_lowercase()`.
pub fn mentions(text: &str, lower: &str, skill: &str) -> bool {
    aliases_for(skill).iter().any(|a| contains_term(lower, a))
        || case_sensitive_aliases_for(skill).iter().any(|a| contains_term(text, a))
}

pub fn mention_count(text: &str, lower: &str, skill: &str) -> usize {
    aliases_for(skill).iter().map(|a| count_term(lower, a)).sum::<usize>()
        + case_sensitive_aliases_for(skill)
            .iter()
            .map(|a| count_term(text, a))
            .sum::<usize>()
}

pub fn is_tech(name: &str) -> bool {
    find_def(name).map(|d| d.is_tech).unwrap_or(true)
}

/// Detect all dictionary skills plus extra (user) skills present in `text`.
pub fn detect(text: &str, extra: &[String]) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut found: Vec<String> = Vec::new();

    for def in SKILLS {
        if mentions(text, &lower, def.name) {
            found.push(def.name.to_string());
        }
    }

    for skill in extra {
        let canonical_name = canonical(skill);
        if found.iter().any(|f| f.eq_ignore_ascii_case(&canonical_name)) {
            continue;
        }
        let term = skill.trim().to_lowercase();
        if term.chars().count() >= 2 && contains_term(&lower, &term) {
            found.push(canonical_name);
        }
    }

    found
}
