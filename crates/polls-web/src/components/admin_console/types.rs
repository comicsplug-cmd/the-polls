use polls_service::admin::OverviewView;
use polls_service::secrets::SecretsView;
use polls_store::admin::{AdminAccountRow, AuditRow, RiskSignalRow};
use polls_store::refunds::{PaymentLookup, RefundQueueRow};

pub struct DashboardData<'a> {
    pub overview: &'a OverviewView,
    pub refunds: &'a [RefundQueueRow],
    pub accounts: &'a [AdminAccountRow],
    pub audit: &'a [AuditRow],
    pub audit_total: i64,
    pub audit_page: i64,
    pub risk_signals: &'a [RiskSignalRow],
    pub secrets: &'a SecretsView,
    pub lookup: Option<&'a PaymentLookup>,
    pub csrf: &'a str,
    pub username: &'a str,
    pub notice: Option<&'a str>,
    pub error: Option<&'a str>,
    pub audit_per_page: i64,
    pub elections_total: usize,
    pub elections_pages: i64,
    pub elections_page: i64,
    pub elections_kind: &'a str,
    pub elections_per_page: i64,
}
