% ST: statistics (Octave's statistics package)
% octave-pkg: statistics
% check: a b c d e f g h k l m n o p q r s t u
x = [2 4 4 4 5 5 7 9];
a = [mean(x) median(x) mode(x) std(x) var(x) std(x, 1)];
b = prctile(x, [25 50 75]);
c = quantile([1 2 3 4 5], 0.3);
d = skewness([1 2 3 10]);
e = kurtosis([1 2 3 10]);
f = zscore([1 2 3]);
g = corrcoef([1 2 3 4], [2 4 5 9]);
h = cov([1 2; 3 5; 4 4]);
k = [normcdf(1.96) norminv(0.975) tcdf(2, 5) tinv(0.95, 10) chi2cdf(3, 2) fcdf(2, 3, 4)];
l = [poisspdf(2, 3) binopdf(3, 10, 0.4) expcdf(1, 2) unifcdf(0.3, 0, 1)];
[hh, pp] = ttest([5.1 4.9 5.6 5.8 6.0 5.2], 5);
m = [hh pp];
[hh, pp] = ttest2([1 2 3 4 5], [3 4 5 6 8]);
n = [hh pp];
o = anova1([1 2 3 4 5 6], [1 1 2 2 3 3], 'off');
p = round(regress([1; 3; 2; 5], [ones(4, 1) (1:4)']) * 1e9) / 1e9;
q = accumarray([1; 2; 1; 3], [10; 20; 30; 40]);
r = histc([1 2 2 3 5], 1:5);
s = [cummax([1 3 2 5 4]); cummin([5 3 4 1 2])];
t = [gamma(5) gammaln(10) beta(2, 3) erfinv(0.5) nchoosek(6, 2) factorial(5)];
u = [gammainc(1, 2) betainc(0.5, 2, 3)];
