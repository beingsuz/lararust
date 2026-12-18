<?php

use App\Helpers\ExtensionHelper;
use App\Models\Category;
use App\Models\Order;
use App\Models\Product;
use App\Models\Server;
use App\Models\Service;
use App\Models\User;
use Illuminate\Database\Eloquent\Model;

[$script, $appPath, $port, $round] = $argv;

require $appPath . '/vendor/autoload.php';
$app = require $appPath . '/bootstrap/app.php';
$app->make(Illuminate\Contracts\Console\Kernel::class)->bootstrap();

Model::unguard();

$server = Server::firstOrCreate(['extension' => 'Plesk', 'type' => 'server'], ['name' => 'Plesk']);
foreach (['host' => 'http://127.0.0.1:' . $port . '/', 'username' => 'admin', 'password' => 'hunter2-plesk-secret'] as $key => $value) {
    $server->settings()->updateOrCreate(['key' => $key], ['value' => $value, 'encrypted' => $key === 'password', 'type' => 'string']);
}

$category = Category::firstOrCreate(['slug' => 'hosting'], ['name' => 'Hosting', 'full_slug' => 'hosting', 'sort' => 0]);
$product = Product::firstOrCreate(['slug' => 'web-hosting'], ['name' => 'Web Hosting', 'category_id' => $category->id, 'sort' => 0, 'allow_quantity' => 'disabled', 'hidden' => 0, 'server_id' => $server->id]);
$product->settings()->updateOrCreate(['key' => 'plan'], ['value' => 'Default Domain', 'type' => 'string']);
$plan = $product->plans()->firstOrCreate(['name' => 'Monthly'], ['type' => 'recurring', 'billing_period' => 1, 'billing_unit' => 'month', 'sort' => 0]);

function shadow_service($round, $who, $domain, $product, $plan, $pleskId = null)
{
    $user = User::create(['first_name' => ucfirst($who), 'last_name' => 'Round' . $round, 'email' => $who . $round . '@example.com', 'password' => bcrypt('secret')]);
    if ($pleskId !== null) {
        $user->properties()->create(['key' => 'plesk_id', 'name' => 'Plesk ID', 'value' => $pleskId]);
    }
    $order = Order::create(['user_id' => $user->id, 'currency_code' => 'USD']);
    $service = Service::create(['status' => 'pending', 'order_id' => $order->id, 'product_id' => $product->id, 'user_id' => $user->id, 'currency_code' => 'USD', 'quantity' => 1, 'price' => 10, 'plan_id' => $plan->id]);
    $service->properties()->create(['key' => 'domain', 'name' => 'Domain', 'value' => $domain]);

    return $service;
}

$existing = shadow_service($round, 'ada', 'site-a-' . $round . '.example', $product, $plan, '33');
$fresh = shadow_service($round, 'grace', 'site-b-' . $round . '.example', $product, $plan);
$failing = shadow_service($round, 'linus', 'fail-' . $round . '.example', $product, $plan);

$calls = [
    'testConfig' => fn () => ExtensionHelper::testConfig($server, ExtensionHelper::settingsToArray($server->settings)),
    'getProductConfig' => fn () => ExtensionHelper::getProductConfig($server),
    'getCheckoutConfig' => fn () => ExtensionHelper::getCheckoutConfig($product),
    'createServer existing customer' => fn () => ExtensionHelper::createServer($existing->fresh()),
    'createServer new customer' => fn () => ExtensionHelper::createServer($fresh->fresh()),
    'createServer rejected domain' => fn () => ExtensionHelper::createServer($failing->fresh()),
    'suspendServer' => fn () => ExtensionHelper::suspendServer($existing->fresh()),
    'unsuspendServer' => fn () => ExtensionHelper::unsuspendServer($existing->fresh()),
    'terminateServer' => fn () => ExtensionHelper::terminateServer($fresh->fresh()),
    'suspendServer after terminate' => fn () => ExtensionHelper::suspendServer($fresh->fresh()),
];

foreach ($calls as $label => $call) {
    try {
        $result = json_encode($call(), JSON_UNESCAPED_SLASHES | JSON_PARTIAL_OUTPUT_ON_ERROR);
        echo str_pad($label, 32) . ' ok ' . substr((string) $result, 0, 110) . "\n";
    } catch (Throwable $e) {
        echo str_pad($label, 32) . ' threw ' . get_class($e) . ': ' . substr($e->getMessage(), 0, 90) . "\n";
    }
}
